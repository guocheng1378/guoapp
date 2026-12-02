package core

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

type nativeHongguoRequest struct {
	Offset  int    `json:"offset"`
	Session string `json:"session_id"`
	Scene   string `json:"req_scene"`
}

func nativeHongguoRequestForTest(t *testing.T, request *http.Request) nativeHongguoRequest {
	t.Helper()
	var payload nativeHongguoRequest
	if request.URL.Path != "/reading/distribution/category/landpage/v/" || json.NewDecoder(request.Body).Decode(&payload) != nil {
		t.Errorf("unexpected request, only synthetic catalog text is allowed: %s", request.URL.Path)
	}
	return payload
}

func nativeHongguoResponse(request *http.Request, next int, more bool, session string, ids ...string) *http.Response {
	rows := make([]map[string]any, 0, len(ids))
	for _, id := range ids {
		rows = append(rows, map[string]any{"series_id": id, "series_title": "合成目录 " + id})
	}
	body, _ := json.Marshal(map[string]any{"data": map[string]any{
		"next_offset": next, "has_more": more, "session_id": session, "video_data": rows,
	}})
	return sourceFixtureResponse(request, http.StatusOK, string(body))
}

func reopenCatalogEngine(t *testing.T, directory string, transport sourceFixtureTransport) *nativeEngine {
	t.Helper()
	engine, err := newNativeEngine(directory)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(engine.downloads.close)
	engine.downloader.client.Transport = transport
	engine.downloader.limiter = newRequestLimiter(3, 0)
	engine.downloader.cfg.Retries = 1
	// 懒加载：测试直接读引擎字段前先触发一次加载（语义与旧版一致）。
	engine.ensureLoaded()
	return engine
}

// flushCatalogDiskForTest 立刻把合并窗里待写的剧库快照落盘。
// 落盘改成合并窗后，测试要断言盘上内容时必须显式冲刷一次。
func flushCatalogDiskForTest(t *testing.T, engine *nativeEngine) {
	t.Helper()
	if err := engine.flushCatalogDisk(); err != nil {
		t.Fatal(err)
	}
}

// awaitCatalogSaveError 等合并窗里的后台写盘落地并回报失败。
// 写盘失败改为后台感知后，测试不能假设错误在同一个调用栈里返回。
func awaitCatalogSaveError(t *testing.T, engine *nativeEngine) error {
	t.Helper()
	deadline := time.Now().Add(5 * time.Second)
	for time.Now().Before(deadline) {
		engine.mu.Lock()
		err := engine.catalogSaveError
		engine.mu.Unlock()
		if err != nil {
			return err
		}
		time.Sleep(10 * time.Millisecond)
	}
	return nil
}






// TestNativeCatalogCoalescesDeferredWrites 验证落盘合并窗：窗口内的连续变更
// 只落盘一次，且落的是最新快照（不是第一份）。
func TestNativeCatalogCoalescesDeferredWrites(t *testing.T) {
	engine := sourceFixtureEngine(t, func(request *http.Request) (*http.Response, error) {
		return nil, errors.New("network forbidden")
	})
	path := filepath.Join(engine.directory, "catalogs.json")
	if err := engine.saveCatalogCache(sourceHongguo, &nativeCatalogResult{
		Items: []nativeDrama{{ID: "hongguo:1", Title: "第一页"}}, Page: 1, HasMore: true,
	}); err != nil {
		t.Fatal(err)
	}
	if err := engine.saveCatalogCache(sourceHongguo, &nativeCatalogResult{
		Items: []nativeDrama{{ID: "hongguo:1", Title: "第一页"}, {ID: "hongguo:2", Title: "第二页"}}, Page: 2, HasMore: true,
	}); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(path); !os.IsNotExist(err) {
		t.Fatal("目录变更被立即写盘，落盘合并窗没有生效")
	}
	flushCatalogDiskForTest(t, engine)
	body, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	var disk nativeCatalogDisk
	if err := json.Unmarshal(body, &disk); err != nil {
		t.Fatal(err)
	}
	if len(disk.Catalogs[sourceHongguo]) != 2 {
		t.Fatal("合并窗落盘的不是最新快照", len(disk.Catalogs[sourceHongguo]))
	}
	if disk.States[sourceHongguo].Page != 2 {
		t.Fatal("合并窗落盘的翻页位置不是最新的", disk.States[sourceHongguo].Page)
	}
	// 冲刷后内存与盘上一致，重开引擎读到的就是最新状态。
	restarted := reopenCatalogEngine(t, engine.directory, nil)
	if cached := restarted.nativeCached(sourceHongguo); len(cached.Items) != 2 || cached.Page != 2 {
		t.Fatal("冲刷后重开引擎没有读到合并窗里的最新快照", cached.Page, len(cached.Items))
	}
}

// TestNativeCatalogCacheLoadsOnFirstUse 验证磁盘缓存改成懒加载：构造引擎不再
// 读盘，第一次真正用到时才加载，且加载后语义与原来一致（目录与状态都在）。
func TestNativeCatalogCacheLoadsOnFirstUse(t *testing.T) {
	directory := t.TempDir()
	stamp := time.Now().Add(-nativeCatalogTTL - time.Minute)
	body, err := json.Marshal(nativeCatalogDisk{
		Version: 3,
		Catalogs: map[string][]nativeDrama{
			sourceHongguo: {{ID: "hongguo:1", Title: "磁盘记录"}},
		},
		States: map[string]nativeCatalogState{
			sourceHongguo: {UpdatedAt: stamp, Page: 3, HasMore: true},
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(directory, "catalogs.json"), body, 0600); err != nil {
		t.Fatal(err)
	}
	engine, err := newNativeEngine(directory)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(engine.downloads.close)
	engine.mu.Lock()
	loaded := len(engine.catalogs) > 0
	engine.mu.Unlock()
	if loaded {
		t.Fatal("构造引擎时就把磁盘目录读进内存，懒加载没有生效")
	}
	cached := engine.nativeCached(sourceHongguo)
	if len(cached.Items) != 1 || cached.Page != 3 || !cached.HasMore {
		t.Fatal("首次访问没有返回磁盘目录", cached.Page, len(cached.Items))
	}
	if cached.Fresh {
		t.Fatal("磁盘记录的更新时间已判定为过期，不该是新鲜数据")
	}
	engine.mu.Lock()
	state := engine.catalogStates[sourceHongguo]
	engine.mu.Unlock()
	if state.UpdatedAt.IsZero() || !state.UpdatedAt.Equal(stamp) {
		t.Fatal("磁盘状态的更新时间没有一起加载", state.UpdatedAt)
	}
}

func TestNativeCatalogSizeLimitPreservesPreviousFile(t *testing.T) {
	// 安全阀已提到 512 MiB，直接构造超限数据会吃掉半 GB 内存并拖慢构建：
	// 注入 1 KiB 复现同一分支（判定逻辑与常量无关）。
	previousLimit := nativeCatalogMaxBytes
	nativeCatalogMaxBytes = 1 << 10
	t.Cleanup(func() { nativeCatalogMaxBytes = previousLimit })
	var requests atomic.Int32
	engine := sourceFixtureEngine(t, func(request *http.Request) (*http.Response, error) {
		requests.Add(1)
		return nil, errors.New("network forbidden")
	})
	if err := engine.saveCatalogCache(sourceHongguo, &nativeCatalogResult{Items: []nativeDrama{{ID: "hongguo:1", Title: "已保存"}}, Page: 1, HasMore: true}); err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(engine.directory, "catalogs.json")
	// 合并窗：先冲一次拿到已保存的那一份，超限之后盘上内容必须原样不动。
	flushCatalogDiskForTest(t, engine)
	before, _ := os.ReadFile(path)
	result := nativeCatalogResult{Items: []nativeDrama{{ID: "hongguo:2", Title: "未保存", Description: strings.Repeat("x", nativeCatalogMaxBytes)}}, Page: 2, HasMore: true}
	err := engine.saveCatalogCache(sourceHongguo, &result)
	// 3590992 起落盘失败不再取消新鲜度（内存数据有效，重拉解决不了磁盘问题）：
	// 超限数据被拒、错误照报、横幅照显，但 Fresh 保持 true，TTL 内切回不重拉。
	if !errors.Is(err, errNativeCatalogLimit) || !result.Fresh || !strings.Contains(result.Warning, "上限") {
		t.Fatal("oversized data was silently accepted", err, result.Warning)
	}
	if _, err := engine.nativeCatalog(context.Background(), nativeInput{Source: sourceHongguo, Page: 3}); err != nil || requests.Load() != 0 {
		t.Fatal("size limit did not stop additional paging", err, requests.Load())
	}
	after, _ := os.ReadFile(path)
	if !bytes.Equal(before, after) || len(engine.nativeCached(sourceHongguo).Items) != 2 {
		t.Fatal("size limit lost either the previous disk data or pending memory data")
	}
	restarted := reopenCatalogEngine(t, engine.directory, nil)
	if cached := restarted.nativeCached(sourceHongguo); len(cached.Items) != 1 || cached.Page != 1 {
		t.Fatal("restart skipped the last durable catalog")
	}
}


func TestNativeSourceRecordSaveFailureAndRetryDuringBackoff(t *testing.T) {
	var requests atomic.Int32
	engine := sourceFixtureEngine(t, func(request *http.Request) (*http.Response, error) {
		requests.Add(1)
		return nil, errors.New("network forbidden")
	})
	engine.changeSourceRecord(sourceHongguo, func(record *nativeSourceRecord) {
		record.Stage = "已完成"
		record.Health = &nativeSourceHealth{State: "ok", Sample: "原诊断"}
	})
	path := filepath.Join(engine.directory, "sources.json")
	if err := os.Rename(path, path+".saved"); err != nil {
		t.Fatal(err)
	}
	if err := os.Mkdir(path, 0700); err != nil {
		t.Fatal(err)
	}
	engine.changeSourceRecord(sourceHongguo, func(record *nativeSourceRecord) {
		record.RetryAt = time.Now().Add(time.Minute)
		record.Health = &nativeSourceHealth{State: "catalogOnly", Sample: "新诊断"}
	})
	status, err := engine.startSourceTask(sourceHongguo, "retrySave", nativeDrama{})
	if err != nil || status.StorageError == "" || status.Stage != "等待保存" || status.Health.Sample != "新诊断" || requests.Load() != 0 {
		t.Fatal("failed task persistence was hidden or blocked by network cooldown", err, status)
	}
	if err := os.Rename(path, path+".blocked"); err != nil {
		t.Fatal(err)
	}
	if err := os.Rename(path+".saved", path); err != nil {
		t.Fatal(err)
	}
	status, err = engine.startSourceTask(sourceHongguo, "retrySave", nativeDrama{})
	if err != nil || status.StorageError != "" || status.Stage != "已完成" || requests.Load() != 0 {
		t.Fatal("task record retry did not recover", err, status)
	}
	restarted := reopenCatalogEngine(t, engine.directory, nil)
	if restarted.sourceStatus(sourceHongguo).Health.Sample != "新诊断" {
		t.Fatal("retry did not save the new health report")
	}
	engine.mu.Lock()
	record := engine.sourceRecords[sourceHongguo]
	record.Stage = strings.Repeat("x", nativeSourceMaxBytes)
	engine.sourceRecords[sourceHongguo] = record
	err = engine.saveSourceRecordsLocked()
	engine.mu.Unlock()
	if !errors.Is(err, errNativeSourceLimit) || engine.sourceStatus(sourceHongguo).StorageError == "" {
		t.Fatal("oversized task records were silently dropped", err)
	}
	restarted = reopenCatalogEngine(t, engine.directory, nil)
	if restarted.sourceStatus(sourceHongguo).Health.Sample != "新诊断" {
		t.Fatal("oversized records replaced the previous saved report")
	}
}
