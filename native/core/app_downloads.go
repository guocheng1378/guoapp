package core

import (
	rustDownloads "rust-anything.local/portapi_downloads_rs"

	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"sort"

	"sync"
	"time"
)

var errNativeLocalFile = errors.New("本地文件缺失或不完整，请重新下载或选择在线播放")

type nativeDownloadEpisode struct {
	Chapter Chapter `json:"chapter"`
	Index   int     `json:"index"`
}

type nativeDownloadJob struct {
	ID            string      `json:"id"`
	Drama         nativeDrama `json:"drama"`
	Chapter       Chapter     `json:"chapter"`
	Index         int         `json:"index"`
	Quality       int         `json:"quality"`
	ActualQuality int         `json:"actualQuality"`
	State         string      `json:"state"`
	Archived      bool        `json:"archived,omitempty"`
	Folder        string      `json:"folder,omitempty"`
	Bytes         int64       `json:"bytes"`
	Total         int64       `json:"total"`
	Progress      float64     `json:"progress"`
	Error         string      `json:"error,omitempty"`
	Created       int64       `json:"created"`
	Revision      int64       `json:"revision,omitempty"`
	// 离线弹幕缓存状态（缓存成功后回写）：时长兜底下次补缓存、
	// Cached/Count 供下载页展示「已缓存 N 条」。
	DurationMS    int64 `json:"durationMs,omitempty"`
	DanmakuCached bool  `json:"danmakuCached,omitempty"`
	DanmakuCount  int   `json:"danmakuCount,omitempty"`
}

type nativeDownloadRecord struct {
	nativeDownloadJob
	File string `json:"file,omitempty"`
	Key  string `json:"key,omitempty"`
}

type nativeDownloadResult struct {
	file    string
	key     string
	quality int
}

type nativeDownloads struct {
	mu   sync.Mutex
	root string
	// migrationLeftover 记录上次下载目录迁移后没能删掉的旧目录位置，
	// 由 downloadDirectory / moveDownloads 回传界面提示清理。读写均在
	// mu 保护下进行。
	migrationLeftover string
	engine            *nativeEngine
	jobs              map[string]*nativeDownloadRecord
	active            map[string]context.CancelFunc
	closed            bool
	moving            bool
	mediaBusy         bool
	loadErr           error
	// batchSave 为 true 时单条控制操作只改内存，由批量调用方统一落盘
	// （500 条批量操作逐条 Marshal + Sync 整份索引会把 UI 卡十几秒）。受 mu 保护。
	batchSave   bool
	workers     sync.WaitGroup
	lastSaved   time.Time
	concurrency int
	bySource    bool
	resolve     func(context.Context, nativeDownloadJob) (providerMedia, error)
}

func nativeDownloadID(drama string, episode int) string{
	// 已切 Rust（portapi-downloads-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDownloads.PortNativeDownloadID(drama, episode)
}

func nativeDownloadVersion(job nativeDownloadJob) string {
	// 已切 Rust（portapi-downloads-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDownloads.PortNativeDownloadVersion(job.Created, job.Bytes, job.ActualQuality, job.Revision)
}


func (manager *nativeDownloads) unarchivedCountLocked() int {
	count := 0
	for _, job := range manager.jobs {
		if !job.Archived {
			count++
		}
	}
	return count
}

func newNativeDownloads(engine *nativeEngine) *nativeDownloads {
	manager := &nativeDownloads{root: nativeDownloadLocation(engine.directory), engine: engine,
		jobs: map[string]*nativeDownloadRecord{}, active: map[string]context.CancelFunc{}}
	settings := engine.resourceSettings()
	manager.concurrency, manager.bySource = settings.DownloadConcurrency, settings.DownloadBySource
	manager.resolve = func(ctx context.Context, job nativeDownloadJob) (providerMedia, error) {
		return engine.downloader.resolveProviderMedia(ctx, Task{
			DramaID: job.Drama.ID, DramaTitle: job.Drama.Title, Chapter: job.Chapter, Index: job.Index})
	}
	manager.loadErr = manager.load()
	return manager
}

func (manager *nativeDownloads) load() error {
	if err := os.MkdirAll(manager.root, 0700); err != nil {
		return errors.New("无法创建下载目录，请检查存储空间和权限")
	}
	path := filepath.Join(manager.root, "index.json")
	records, err := readNativeDownloadIndex(path)
	if err != nil {
		// 主索引损坏（断电写半截/磁盘错误）时回退上一份备份：mp4 都还在盘上，
		// 不该因为索引读不出来就让整个下载库不可见、且后续写入永久锁死。
		if backup, backupErr := readNativeDownloadIndex(path + ".bak"); backupErr == nil {
			records, err = backup, nil
		}
	}
	if err != nil {
		return err
	}
	for _, record := range records {
		record.Drama = migrateNativeDrama(record.Drama)
		if !nativeDownloadAvailable(record.nativeDownloadJob) {
			manager.jobs[record.ID] = record
			continue
		}
		switch record.State {
		case "removing":
			if err := os.RemoveAll(manager.jobDirectory(record.nativeDownloadJob)); err != nil {
				return err
			}
			manager.removeDanmakuFile(record.ID)
			continue
		case "downloading", "queued":
			record.State = "paused"
			record.Error = "上次下载已暂停，点击继续"
		case "paused", "failed", "completed":
		default:
			continue
		}
		manager.jobs[record.ID] = record
	}
	return nil
}

// readNativeDownloadIndex 读取并校验一份索引；只读盘，不做任何写入。
func readNativeDownloadIndex(path string) ([]*nativeDownloadRecord, error) {
	info, err := os.Stat(path)
	if os.IsNotExist(err) {
		return nil, nil
	}
	if err != nil || !info.Mode().IsRegular() || info.Size() > 32<<20 {
		return nil, errors.New("无法读取下载记录，原文件已保留")
	}
	data, err := os.ReadFile(path)
	var records []*nativeDownloadRecord
	if err != nil || json.Unmarshal(data, &records) != nil || records == nil {
		return nil, errors.New("下载记录无法解析，原文件已保留")
	}
	seen := map[string]bool{}
	for _, record := range records {
		if record == nil || record.Index < 1 || record.ID != nativeDownloadID(record.Drama.ID, record.Index) || seen[record.ID] {
			return nil, errors.New("下载记录条目无效，原索引和文件已保留")
		}
		seen[record.ID] = true
		if record.File != "" && record.File != "media.mp4" && record.File != "index.m3u8" {
			return nil, errors.New("下载记录文件信息无效，原索引和文件已保留")
		}
		switch record.State {
		case "removing", "downloading", "queued", "paused", "failed", "completed":
		default:
			return nil, errors.New("下载记录状态无效，原索引和文件已保留")
		}
		// Folder 只收紧「不许逃出下载根」：旧版本按源分目录写过 folder，用户
		// 关掉 downloadBySource 后不能因此拒绝整份索引（jobDirectory 本身也带
		// 前缀断言）。带 ".." 或绝对路径的值就地丢弃，回落到 <root>/<ID>。
		if record.Folder != "" && !nativeDownloadFolderSafe(record.Folder) {
			record.Folder = ""
		}
	}
	return records, nil
}

func nativeDownloadFolderSafe(folder string) bool{
	// 已切 Rust（portapi-downloads-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return rustDownloads.PortNativeDownloadFolderSafe(folder)
}

func nativeDownloadWrite(path string, data []byte) error {
	file, err := os.CreateTemp(filepath.Dir(path), ".download-write-")
	if err != nil {
		return err
	}
	temporary := file.Name()
	defer os.Remove(temporary)
	if err = file.Chmod(0600); err == nil {
		_, err = file.Write(data)
	}
	if err == nil {
		err = file.Sync()
	}
	closeErr := file.Close()
	if err != nil {
		return err
	}
	if closeErr != nil {
		return closeErr
	}
	// 覆盖前把旧索引留一份 .bak：真写坏了（断电/磁盘满）load 还能回退。
	if _, statErr := os.Stat(path); statErr == nil {
		_ = os.Remove(path + ".bak")
		_ = os.Rename(path, path+".bak")
	}
	return os.Rename(temporary, path)
}

func (manager *nativeDownloads) saveLocked() error {
	if manager.loadErr != nil {
		return manager.loadErr
	}
	records := make([]nativeDownloadRecord, 0, len(manager.jobs))
	for _, job := range manager.jobs {
		records = append(records, *job)
	}
	sort.Slice(records, func(i, j int) bool { return records[i].Created < records[j].Created })
	data, err := json.Marshal(records)
	if err != nil {
		return err
	}
	if len(data) > 32<<20 {
		return errors.New("下载记录超过保存上限，原索引已保留")
	}
	if err = nativeDownloadWrite(filepath.Join(manager.root, "index.json"), data); err != nil {
		return errors.New("保存下载记录失败，请检查剩余存储空间")
	}
	manager.lastSaved = time.Now()
	return nil
}

func (manager *nativeDownloads) snapshot() ([]nativeDownloadJob, error) {
	manager.mu.Lock()
	defer manager.mu.Unlock()
	if manager.loadErr != nil {
		return nil, manager.loadErr
	}
	jobs := make([]nativeDownloadJob, 0, len(manager.jobs))
	for _, record := range manager.jobs {
		if nativeDownloadAvailable(record.nativeDownloadJob) {
			jobs = append(jobs, record.nativeDownloadJob)
		}
	}
	sort.Slice(jobs, func(i, j int) bool {
		if jobs[i].Created == jobs[j].Created {
			return jobs[i].Index < jobs[j].Index
		}
		return jobs[i].Created > jobs[j].Created
	})
	return jobs, nil
}

// snapshotSince 返回下载列表快照，并附带内容指纹（jobs 序列化后的 sha256 前 8 字节）。
// since 与当前指纹相同时只回指纹、不带 jobs：界面 2 秒一次的轮询在状态没变时
// 不必再序列化整张列表、跨语言传输再由 Dart 重建一遍。
func (manager *nativeDownloads) snapshotSince(since string) (map[string]any, error) {
	jobs, err := manager.snapshot()
	if err != nil {
		return nil, err
	}
	data, err := json.Marshal(jobs)
	if err != nil {
		return nil, err
	}
	hash := sha256.Sum256(data)
	fingerprint := hex.EncodeToString(hash[:8])
	if since == fingerprint {
		return map[string]any{"fingerprint": fingerprint}, nil
	}
	return map[string]any{"jobs": json.RawMessage(data), "fingerprint": fingerprint}, nil
}

func (manager *nativeDownloads) enqueue(input nativeInput) (int, error) {
	return manager.enqueueContext(context.Background(), input)
}

func (manager *nativeDownloads) enqueueContext(ctx context.Context, input nativeInput) (int, error) {
	if !nativeDramaAvailable(input.Drama) {
		return 0, errNativeBuildSource
	}
	if _, _, valid := splitProviderDramaID(input.Drama.ID); !valid {
		return 0, errors.New("剧集信息无效")
	}
	if len(input.Entries) == 0 || len(input.Entries) > 500 {
		return 0, errors.New("请选择 1 至 500 集加入下载")
	}
	for _, entry := range input.Entries {
		if !nativeChapterAvailable(input.Drama, entry.Chapter) {
			return 0, errNativeBuildSource
		}
		if entry.Index < 1 || entry.Index > 100000 {
			return 0, errors.New("下载集数无效")
		}
	}
	manager.mu.Lock()
	defer manager.mu.Unlock()
	if manager.closed || manager.moving {
		return 0, errors.New("下载目录正在迁移或队列已关闭，请稍后重试")
	}
	if manager.loadErr != nil {
		return 0, manager.loadErr
	}
	added := []string{}
	previous := map[string]nativeDownloadRecord{}
	repaired := 0
	tasks := manager.unarchivedCountLocked()
	rollback := func() {
		for id, old := range previous {
			*manager.jobs[id] = old
		}
		for _, id := range added {
			delete(manager.jobs, id)
		}
	}
	for _, entry := range input.Entries {
		if err := ctx.Err(); err != nil {
			rollback()
			return 0, err
		}
		id := nativeDownloadID(input.Drama.ID, entry.Index)
		if existing := manager.jobs[id]; existing != nil {
			if input.Force {
				if _, changed := previous[id]; !changed {
					previous[id] = *existing
				}
				existing.Drama = mergeNativeDrama(existing.Drama, input.Drama)
			}
			if input.Force && (existing.State == "failed" || existing.State == "completed" && !manager.localFilesValid(*existing)) {
				if existing.Archived {
					if tasks >= 5000 {
						rollback()
						return 0, errors.New("下载任务已满，请先清理已完成任务")
					}
					tasks++
				}
				repaired++
				existing.Chapter, existing.Quality = entry.Chapter, input.Quality
				existing.State, existing.Error, existing.Archived = "queued", "", false
			}
			continue
		}
		if tasks >= 5000 {
			rollback()
			return 0, errors.New("下载记录已满，请清理不再需要的任务")
		}
		manager.jobs[id] = &nativeDownloadRecord{nativeDownloadJob: nativeDownloadJob{
			ID: id, Drama: input.Drama, Chapter: entry.Chapter, Index: entry.Index,
			Quality: input.Quality, State: "queued", Created: time.Now().UnixMilli()}}
		if manager.bySource {
			manager.jobs[id].Folder = input.Drama.Source + "/" + id
		}
		added = append(added, id)
		tasks++
	}
	if err := manager.saveLocked(); err != nil {
		rollback()
		return 0, err
	}
	manager.scheduleLocked()
	return len(added) + repaired, nil
}

func (manager *nativeDownloads) control(id, action string) error {
	return manager.controlExpected(id, action, "")
}

func (manager *nativeDownloads) controlExpected(id, action, version string) error {
	manager.mu.Lock()
	defer manager.mu.Unlock()
	if manager.loadErr != nil {
		return manager.loadErr
	}
	if manager.closed || manager.moving {
		return errors.New("下载目录正在迁移或队列已关闭，请稍后重试")
	}
	if action == "remove" && manager.mediaBusy {
		return errors.New("请等待合并或导出完成后再删除分集")
	}
	if version != "" {
		job := manager.jobs[id]
		if job == nil {
			return nil
		}
		if action != "remove" || job.State != "completed" || nativeDownloadVersion(job.nativeDownloadJob) != version {
			return errors.New("原分集已改变，已保留文件")
		}
	}
	previous := map[string]nativeDownloadRecord{}
	cancelIDs := []string{}
	remember := func(job *nativeDownloadRecord) { previous[job.ID] = *job }
	switch action {
	case "pauseAll", "resumeAll":
		for _, job := range manager.jobs {
			if !nativeDownloadAvailable(job.nativeDownloadJob) {
				continue
			}
			if action == "pauseAll" && (job.State == "queued" || job.State == "downloading") {
				remember(job)
				job.State = "paused"
				cancelIDs = append(cancelIDs, job.ID)
			}
			if action == "resumeAll" && (job.State == "paused" || job.State == "failed") {
				remember(job)
				job.State, job.Error, job.Archived = "queued", "", false
			}
		}
	case "pause", "resume", "remove", "archive", "restore":
		job := manager.jobs[id]
		if job == nil {
			return errors.New("下载任务不存在，请刷新列表")
		}
		if !nativeDownloadAvailable(job.nativeDownloadJob) {
			return errNativeBuildSource
		}
		remember(job)
		switch action {
		case "archive", "restore":
			if job.State != "completed" {
				return errors.New("只能清理已完成的下载任务，未完成的分集请先暂停或取消")
			}
			if action == "restore" && job.Archived && manager.unarchivedCountLocked() >= 5000 {
				return errors.New("下载任务已满，请先清理其他已完成任务；视频仍保留")
			}
			job.Archived = action == "archive"
		case "pause":
			if job.State == "queued" || job.State == "downloading" {
				job.State = "paused"
				cancelIDs = append(cancelIDs, id)
			}
		case "resume":
			if job.State == "paused" || job.State == "failed" {
				job.State, job.Error, job.Archived = "queued", "", false
			}
		case "remove":
			job.State, job.Error = "removing", ""
			cancelIDs = append(cancelIDs, id)
		}
	default:
		return errors.New("不支持的下载操作")
	}
	if !manager.batchSave {
		if err := manager.saveLocked(); err != nil {
			for key, value := range previous {
				*manager.jobs[key] = value
			}
			return err
		}
	}
	for _, key := range cancelIDs {
		if cancel := manager.active[key]; cancel != nil {
			cancel()
		}
	}
	if action == "remove" && manager.active[id] == nil {
		job := manager.jobs[id]
		if err := os.RemoveAll(manager.jobDirectory(job.nativeDownloadJob)); err != nil {
			job.Error = "文件正在使用或无法删除，请退出播放后重试"
			if !manager.batchSave {
				_ = manager.saveLocked()
			}
			return errors.New(job.Error)
		}
		manager.removeDanmakuFile(id)
		delete(manager.jobs, id)
		if !manager.batchSave {
			if err := manager.saveLocked(); err != nil {
				job.Error = "文件已删除，记录尚未清理，请重试"
				manager.jobs[id] = job
				return err
			}
		}
	}
	manager.scheduleLocked()
	return nil
}

func (manager *nativeDownloads) scheduleLocked() {
	if manager.closed || manager.moving {
		return
	}
	for len(manager.active) < max(1, manager.concurrency) {
		var next *nativeDownloadRecord
		for _, candidate := range manager.jobs {
			if candidate.State != "queued" || manager.active[candidate.ID] != nil || !nativeDownloadAvailable(candidate.nativeDownloadJob) {
				continue
			}
			if next == nil || candidate.Created < next.Created ||
				(candidate.Created == next.Created && candidate.Index < next.Index) {
				next = candidate
			}
		}
		if next == nil {
			return
		}
		ctx, cancel := context.WithCancel(context.Background())
		next.State, next.Error = "downloading", ""
		manager.active[next.ID] = cancel
		if err := manager.saveLocked(); err != nil {
			next.State, next.Error = "failed", err.Error()
			delete(manager.active, next.ID)
			cancel()
			return
		}
		copy := next.nativeDownloadJob
		manager.workers.Add(1)
		go manager.run(ctx, copy)
	}
}

func (manager *nativeDownloads) progress(id string, downloaded, total int64, progress float64) {
	manager.mu.Lock()
	defer manager.mu.Unlock()
	job := manager.jobs[id]
	if job == nil || job.State != "downloading" {
		return
	}
	job.Bytes, job.Total, job.Progress = downloaded, total, max(0, min(progress, 1))
	// 落盘节流从 1s 放宽到 3s：每个 worker 每秒全量 Marshal 整份 index.json
	// （上限 32MB）会与快照轮询抢 manager.mu，进度观感上 3s 粒度足够。
	// 写盘失败不再静默——记录诊断，便于排查「重启后进度回退」。
	if time.Since(manager.lastSaved) >= 3*time.Second {
		if err := manager.saveLocked(); err != nil {
			manager.engine.downloader.recordDiagnostic(diagnosticEvent{
				Event:   "download_index_save_failed",
				Message: err.Error(),
			})
		}
	}
}

func (manager *nativeDownloads) run(ctx context.Context, job nativeDownloadJob) {
	defer manager.workers.Done()
	result, err := manager.transfer(ctx, job)
	interrupted := ctx.Err() != nil
	manager.mu.Lock()
	defer manager.mu.Unlock()
	if cancel := manager.active[job.ID]; cancel != nil {
		cancel()
	}
	delete(manager.active, job.ID)
	record := manager.jobs[job.ID]
	if record == nil {
		return
	}
	switch {
	case record.State == "removing":
		if removeErr := os.RemoveAll(manager.jobDirectory(job)); removeErr == nil {
			manager.removeDanmakuFile(job.ID)
			delete(manager.jobs, job.ID)
		} else {
			record.State, record.Error = "failed", "文件无法删除，请稍后重试"
		}
	case err == nil:
		record.State, record.Progress = "completed", 1
		record.File, record.Key, record.ActualQuality = result.file, result.key, result.quality
		record.Revision++
		record.Error = ""
	case record.State == "downloading":
		record.State = "failed"
		if interrupted {
			record.Error = "下载已中断，点击重试可继续"
		} else {
			record.Error = friendlyErrorText(err)
		}
	}
	if saveErr := manager.saveLocked(); saveErr != nil && manager.jobs[job.ID] != nil {
		// 不伪造状态迁移：此刻文件可能已经落盘（completed）或已经删除
		// （removing）。改状态会让 UI 显示「失败」而文件其实完好，或反过来。
		// 只把原因挂上去，由下一次落盘/重启的 load() 按真实状态收尾。
		if record.State != "completed" {
			record.Error = "下载记录未能保存：" + saveErr.Error()
		}
	}
	manager.scheduleLocked()
}

func (manager *nativeDownloads) transfer(ctx context.Context, job nativeDownloadJob) (nativeDownloadResult, error) {
	media, err := manager.resolve(ctx, job)
	if err != nil {
		return nativeDownloadResult{}, err
	}
	choices := nativePlaybackChoices(media, job.Quality).media
	if len(choices) == 0 {
		return nativeDownloadResult{}, errors.New("该集没有可用的下载地址")
	}
	var result nativeDownloadResult
	for _, option := range choices[:min(3, len(choices))] {
		if err = ctx.Err(); err != nil {
			break
		}
		result, err = manager.transferMedia(ctx, job, option)
		if err == nil {
			return result, nil
		}
	}
	return nativeDownloadResult{}, err
}

func (manager *nativeDownloads) localPlan(drama string, index int) (nativePlan, bool, error) {
	if !nativeDramaAvailable(nativeDrama{ID: drama}) {
		return nativePlan{}, false, errNativeBuildSource
	}
	manager.mu.Lock()
	defer manager.mu.Unlock()
	record := manager.jobs[nativeDownloadID(drama, index)]
	if record == nil {
		return nativePlan{}, false, nil
	}
	if !nativeDownloadAvailable(record.nativeDownloadJob) {
		return nativePlan{}, false, errNativeBuildSource
	}
	if record.State != "completed" {
		if record.File != "" {
			return nativePlan{}, true, errNativeLocalFile
		}
		return nativePlan{}, false, nil
	}
	path := filepath.Join(manager.jobDirectory(record.nativeDownloadJob), record.File)
	if !manager.localFilesValid(*record) {
		record.State, record.Error = "failed", "本地文件缺失，请重新下载"
		record.Archived = false
		_ = manager.saveLocked()
		return nativePlan{}, true, errNativeLocalFile
	}
	return nativePlan{URL: path, Key: record.Key, Local: true, Quality: record.ActualQuality,
		Qualities: []int{}, Headers: map[string]string{}, RouteCount: 1}, true, nil
}

// danmakuFile 是任务离线弹幕缓存的落盘路径（下载根目录下的 danmaku 子目录，
// 与任务视频目录分开，避免整目录删除/迁移时误伤或漏删）。
func (manager *nativeDownloads) danmakuFile(id string) string {
	return filepath.Join(manager.root, "danmaku", id+".json")
}

// recordSnapshot 取任务与其弹幕文件路径的快照：本地播放挂弹幕会话时
// 用，锁内拷贝避免持有 manager.mu 做网络/JS 调用。
func (manager *nativeDownloads) recordSnapshot(drama string, index int) (nativeDownloadRecord, string, bool) {
	manager.mu.Lock()
	defer manager.mu.Unlock()
	record := manager.jobs[nativeDownloadID(drama, index)]
	if record == nil {
		return nativeDownloadRecord{}, "", false
	}
	return *record, manager.danmakuFile(record.ID), true
}

// removeDanmakuFile 删除任务的离线弹幕缓存；文件本就不存在不算错。
func (manager *nativeDownloads) removeDanmakuFile(id string) {
	if err := os.Remove(manager.danmakuFile(id)); err != nil && !os.IsNotExist(err) {
		// 删不掉不阻塞任务删除：残留文件会在下次缓存时被覆盖。
		_ = err
	}
}

func (manager *nativeDownloads) close() {
	manager.mu.Lock()
	manager.closed = true
	for id, cancel := range manager.active {
		if job := manager.jobs[id]; job != nil && job.State == "downloading" {
			job.State = "paused"
		}
		cancel()
	}
	_ = manager.saveLocked()
	manager.mu.Unlock()
	manager.workers.Wait()
}

func nativeDownloadError(status int) error {
	// 已切 Rust（portapi-downloads-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	return errors.New(rustDownloads.PortNativeDownloadError(status))
}

