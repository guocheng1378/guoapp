package core

import (
	"context"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"
)

// fetchProviderRequest 拉取站源文本：通用重试骨架。
// 站源特化的镜像/加密挑战随实现删除；限流采集与冷却表记录必须保留
// （catalogResponseError 负责把 429/403 写进前台或后台冷却表）。
func (d *Downloader) fetchProviderRequest(ctx context.Context, rawURL, referer string, payload []byte) (string, error) {
	retries := d.cfg.Retries
	if retries <= 0 {
		retries = 3
	}
	if referer == "" {
		referer = rawURL
	}
	method := http.MethodGet
	if payload != nil {
		method = http.MethodPost
	}
	var lastErr error
	for attempt := 1; attempt <= retries; attempt++ {
		if err := ctx.Err(); err != nil {
			return "", err
		}
		if attempt > 1 {
			select {
			case <-time.After(time.Duration(attempt) * time.Second):
			case <-ctx.Done():
				return "", ctx.Err()
			}
		}
		req, err := http.NewRequestWithContext(ctx, method, rawURL, strings.NewReader(string(payload)))
		if err != nil {
			return "", err
		}
		if payload != nil {
			req.Header.Set("Content-Type", "application/json")
			req.Header.Set("Accept", "application/json")
		}
		if cookie, ok := ctx.Value(providerTextCookieKey{}).(string); ok && cookie != "" {
			req.Header.Set("Cookie", cookie)
		}
		req.Header.Set("User-Agent", webMediaUserAgent(rawURL))
		if agent, ok := ctx.Value(providerTextUserAgentKey{}).(string); ok && agent != "" {
			req.Header.Set("User-Agent", agent)
		}
		req.Header.Set("Referer", referer)
		req.Header.Set("Accept-Language", "zh-CN,zh;q=0.9")
		if noCache, _ := ctx.Value(providerTextNoCacheKey{}).(bool); noCache {
			req.Header.Set("Cache-Control", "no-cache")
		}
		if headers, _ := ctx.Value(providerTextHeadersKey{}).(map[string]string); len(headers) > 0 {
			for key, value := range headers {
				if strings.TrimSpace(key) == "" {
					continue
				}
				req.Header.Set(key, value)
			}
		}
		resp, err := d.doCatalogRequestWithTimeout(req, providerTimeout)
		if err != nil {
			lastErr = err
			continue
		}
		body, readErr := io.ReadAll(io.LimitReader(resp.Body, providerMaxBodyBytes+1))
		closeErr := resp.Body.Close()
		if readErr != nil {
			lastErr = readErr
			continue
		}
		if closeErr != nil {
			lastErr = closeErr
			continue
		}
		if len(body) > providerMaxBodyBytes {
			lastErr = fmt.Errorf("response exceeds %d bytes", providerMaxBodyBytes)
			continue
		}
		if resp.StatusCode < 200 || resp.StatusCode >= 300 || catalogResponseBlockReason(resp, body) != "" {
			lastErr = d.catalogResponseError(req, resp, body)
			// 4xx（408/404 除外）与封锁页多为风控，重试同样无效，直接返回；
			// 5xx 换下一次重试。
			if blockReason := catalogResponseBlockReason(resp, body); blockReason != "" ||
				(resp.StatusCode >= 400 && resp.StatusCode < 500 && resp.StatusCode != 408 && resp.StatusCode != 404) {
				return "", lastErr
			}
			continue
		}
		return string(body), nil
	}
	return "", lastErr
}
