package core

import (
	rustRuntimeHosts "rust-anything.local/portapi_runtime_hosts_rs"
	"context"
	"crypto/tls"
	"duanjuapp/native/provider"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"time"
)

type Config struct {
	dataDir         string
	cacheDir        string
	MaxPagesPerSort int
	PageSize        int
	Retries         int
	InsecureTLS     bool
	HuangguoAIURL   string
	HuangdouURL     string
	HongguoURL      string
	HuangjuURL      string
	HuangjuAPIURL   string
	YeguoURL        string
	YeguoAPIURL     string
	HeitaoURL       string
	JinguoDuanjuURL string
	BeaboxURL       string
	Token           string
	AESKeyHex       string
	InterfaceKey    string
	ParamKey        string
	ParamIV         string
	APIBase         string
	CDNURL          string
}

type Downloader struct {
	rankings               rankingCache
	live                   liveCache
	liveEpgMu              sync.Mutex
	liveEpg                map[string]liveEpgCacheEntry
	cfg                    Config
	client                 *http.Client
	providerMu             sync.Mutex
	providerHosts          map[string]string
	limiter                *requestLimiter
	proxyRouter            *proxyRouter
	rankingOnce            sync.Once
	liveOnce               sync.Once
	diagnostics            *diagnosticLog
	apiMu                  sync.Mutex
	apiBase                string
	apiFailures            map[string]time.Time
	legacyOnce             sync.Once
	legacy                 *legacyAPIClient
	refererlessMu          sync.Mutex
	refererlessHosts       map[string]bool
}

func defaultConfig() Config { return Config{MaxPagesPerSort: 50, PageSize: 30, Retries: 2} }

type nativeDrama struct {
	MetadataSchema int      `json:"metadataSchema"`
	ID             string   `json:"id"`
	Source         string   `json:"source"`
	SourceID       string   `json:"sourceId"`
	Title          string   `json:"title"`
	Description    string   `json:"description"`
	Cover          string   `json:"cover"`
	Episodes       int      `json:"episodes"`
	Category       string   `json:"category"`
	VIP            *bool    `json:"vip"`
	Heat           string   `json:"heat,omitempty"`
	Views          string   `json:"views,omitempty"`
	OnlineDate     string   `json:"onlineDate,omitempty"`
	Area           string   `json:"area,omitempty"`
	Year           string   `json:"year,omitempty"`
	Duration       float64  `json:"duration,omitempty"`
	Score          string   `json:"score,omitempty"`
	Tags           []string `json:"tags,omitempty"`
	Actors         []string `json:"actors,omitempty"`
	ReleaseStatus  string   `json:"releaseStatus,omitempty"`
	ContentKind    string   `json:"contentKind,omitempty"`
}

type nativeInput struct {
	LAN              json.RawMessage         `json:"lan"`
	ExpectedVersions map[string]string       `json:"expectedVersions"`
	SystemProxy      nativeSystemProxy       `json:"systemProxy"`
	Settings         nativeResourceSettings  `json:"settings"`
	JobIDs           []string                `json:"jobIds"`
	PlaybackSession  string                  `json:"playbackSession"`
	StartMS          int64                   `json:"startMs"`
	DurationMS       int64                   `json:"durationMs"`
	Board            string                  `json:"board"`
	ListID           string                  `json:"listId"`
	LiveURLs         []string                `json:"liveUrls"`
	LiveSources      []liveSourceInput       `json:"liveSources"` // 带 UA/请求头/内联正文；非空时优先于 LiveURLs
	LiveEPG          []liveSourceInput       `json:"liveEpg"`     // EPG（xmltv）源，只来自 TVBox lives[].epg 或用户手填
	EpgChannels      []liveEpgRef            `json:"epgChannels"` // 需要节目单的频道（台名 + 可选 tvg-id）
	Entries          []nativeDownloadEpisode `json:"entries"`
	JobID            string                  `json:"jobId"`
	Command          string                  `json:"command"`
	Action           string                  `json:"action"`
	SourceConfig     map[string]any          `json:"sourceConfig,omitempty"`
	GateToken        string                  `json:"gateToken,omitempty"` // 在线激活凭证（模块门禁）
	EncKey           string                  `json:"encKey,omitempty"`    // 设备派生密钥（base64，模块按设备加密）
	DeviceToken      string                  `json:"deviceToken,omitempty"` // 设备凭证（新版模块鉴权头）
	DeviceID         string                  `json:"deviceId,omitempty"`    // 设备码（与 DeviceToken 成对）
	Directory        string                  `json:"directory"`
	Cache            string                  `json:"cache,omitempty"`
	Source           string                  `json:"source"`
	Page             int                     `json:"page"`
	Query            string                  `json:"query"`
	Category         string                  `json:"category"`
	Sort             string                  `json:"sort"`
	Drama            nativeDrama             `json:"drama"`
	Chapter          Chapter                 `json:"chapter"`
	Index            int                     `json:"index"`
	Quality          int                     `json:"quality"`
	Route            int                     `json:"route"`
	Session          string                  `json:"session"`
	Sequence         int64                   `json:"sequence"`
	Force            bool                    `json:"force"`
	OfficialOnly     bool                    `json:"officialOnly"`
	// Background：后台预取标记。预取的失败只记进独立冷却表，不污染前台冷却，
	// 用户点播同源剧不会被自己的预取卡住（详见 network_limiter.go）。
	Background bool            `json:"background"`
	Since      string          `json:"since"`
	WebDAV     json.RawMessage `json:"webdav"`
	// Address：模块安装直链（prepareModule 用）。
	Address string `json:"address,omitempty"`
	// Account 是站源账号动作的透传载荷（登录表单、验证码轨迹、验证码场景等），
	// 核心不理解其结构，原样交给模块的 account 函数（见 app_source_account.go）。
	Account json.RawMessage `json:"account,omitempty"`
}

type nativeCatalogResult struct {
	Items       []nativeDrama `json:"items"`
	HasMore     bool          `json:"hasMore"`
	Page        int           `json:"page"`
	Warning     string        `json:"warning,omitempty"`
	LocalSearch bool          `json:"localSearch"`
	Fresh       bool          `json:"fresh"`
	saveError   error
}

type nativePlan struct {
	ExpiresAt       int64  `json:"expiresAt,omitempty"`
	PrefetchedBytes int64  `json:"prefetchedBytes,omitempty"`
	DanmakuID       string `json:"danmakuId,omitempty"`
	DanmakuLocal    bool   `json:"danmakuLocal,omitempty"`
	// 社区跳过预设（秒，真果·鉴下发）：片头结束位置 / 片尾起点距结尾。
	// 0 表示站源未下发，播放器按既有手动标定逻辑处理。
	SkipIntroSeconds        int               `json:"skipIntroSeconds,omitempty"`
	SkipOutroFromEndSeconds int               `json:"skipOutroFromEndSeconds,omitempty"`
	Local                   bool              `json:"local"`
	URL                     string            `json:"url"`
	Headers                 map[string]string `json:"headers"`
	Key                     string            `json:"decryptionKey,omitempty"`
	Quality                 int               `json:"quality"`
	Qualities               []int             `json:"qualities"`
	Session                 string            `json:"session,omitempty"`
	RouteIndex              int               `json:"routeIndex"`
	RouteCount              int               `json:"routeCount"`
	RouteLabels             []string          `json:"routeLabels,omitempty"`
	// RouteOfficial 与 RouteLabels 一一对应：true 表示该线路是站源官方线。
	// 面板据此把第三方线路折叠，避免几十条三方线把官方源淹没。
	RouteOfficial []bool `json:"routeOfficial,omitempty"`
}

type nativeEngine struct {
	lanMu      sync.Mutex
	lan        *nativeLANServer
	settingsMu sync.Mutex
	settings   nativeResourceSettings
	// installIDMu 串行化安装标识的读改写：并发首启时避免各自生成不同 id
	// 互相覆盖（游客注册依赖它稳定，见 app_source_account.go）。
	installIDMu sync.Mutex
	readMu      sync.Mutex
	reads      map[string]nativeReadRequest
	readCount  int
	work       map[string]bool
	downloads  *nativeDownloads
	downloader *Downloader
	directory  string
	// cacheDirectory 是封面/剧库/榜单等可重建缓存的落盘目录（系统缓存目录）；
	// 老引擎或测试直接构造时为空，此时回退到 directory。
	cacheDirectory  string
	mu              sync.Mutex
	catalogs        map[string][]nativeDrama
	catalogStates   map[string]nativeCatalogState
	categoryOptions map[string][]nativeCategory
	// categoryVersions 记录各站源分类缓存对应的在线模块版本：模块升级后
	// 版本变化即视为缓存失效，避免新分类被旧缓存挡住（对齐上游 #169 修复）。
	categoryVersions map[string]string
	recommendations  map[string]nativeRecommendationState
	catalogSaveError error
	sourceSaveError  error
	// catalogWriteMu 保护合并窗里的待写快照（catalogPending）与定时器。
	// 落盘合并窗：剧库每次变更都要整份重写，代价与库大小成正比，
	// 连续翻页时反复 fsync 会把首屏拖成卡顿。这里把写盘合并到
	// nativeCatalogFlushWindow 的窗口里，窗口内的连续变更只落盘一次。
	catalogWriteMu sync.Mutex
	catalogPending []byte
	// catalogPendingSource 是待写快照所属的站源：切源时用它判断要不要先落盘。
	catalogPendingSource string
	catalogTimer         *time.Timer
	// catalogPendingFailed 标记 catalogPending 是一份已写盘失败、被放回窗口等
	// 本引擎重试的快照：重开路径（stopCatalogWrites/flushPendingCatalogWrite）
	// 不得把它冲回盘里「复活」——重启引擎必须从上次真正落盘的快照恢复，
	// 并让「上次保存未完成」的状态冒出来；补写只走重试定时器/显式 retrySave。
	catalogPendingFailed bool
	// retired 标记这个引擎已被同目录的新引擎接管：它不再进合并窗，
	// 变更直接同步落盘，避免旧引擎的内存快照晚到一步把新数据盖回去。
	retired atomic.Bool
	// loadOnce 磁盘缓存懒加载：构造引擎不再同步读 catalogs.json（体积安全阀），
	// 改由第一次真正用到剧库/榜单/直播/站源记录时按需加载。
	loadOnce sync.Once
	// settingsOnce 只负责那份小文件（网络与下载设置）。
	settingsOnce     sync.Once
	covers           *nativeCoverCache
	stream           *nativeStreamServer
	playbacks        map[string]nativePlaybackChoice
	playbackMu       sync.Mutex
	playbackSequence int64
	playbackCancel   context.CancelFunc
	sourceTasks      map[string]*nativeSourceTask
	sourceRecords    map[string]nativeSourceRecord
	sourceCatalogMu  sync.Mutex
	sourceCatalogs   map[string]chan struct{}
	// resolveCache 缓存最近解析出的媒体信息（5 分钟）。红果的取流链
	// （App 接口已失效 → 退回网页兜底）一次解析实测要 8 秒以上，播放
	// 恢复时重新解析会把一次卡顿放大成十几秒停顿。
	resolveCacheMu sync.Mutex
	resolveCache   map[string]nativeResolveCacheEntry
	// calendarMu/calendarCache 追剧周表长期缓存：周表一天最多变一次，
	// 模块缓存原语是进程内存（重启即失），落盘 calendar-v1.json 让
	// 重启后首屏不再白等一次网络。详见 app_calendar_cache.go。
	calendarMu    sync.Mutex
	calendarCache map[string]nativeCalendarEntry
	calendarLoad  sync.Once
}

// nativeResolveCacheEntry 是一条带过期时间的解析结果。
type nativeResolveCacheEntry struct {
	media    providerMedia
	expireAt time.Time
}

var nativeState struct {
	sync.Mutex
	engine *nativeEngine
}

// nativeEngineRegistry 记录每个数据目录当前活跃的引擎。
//
// 用途有两个：
//  1. 同一目录重建引擎（切用户、重载、测试重启）前，把上一个引擎合并窗里
//     待写的剧库落盘，否则新引擎会读到旧快照；
//  2. 读盘前（loadCatalogCache）把该目录待写的快照冲刷掉，保证「读己之写」。
var nativeEngineRegistry struct {
	sync.Mutex
	byDirectory map[string][]*nativeEngine
}

// registerNativeEngine 登记新引擎，并把该目录上其它引擎待写的剧库落盘。
// 落盘失败也不阻塞新引擎；已写失败被放回窗口的快照不在此复活（见
// stopCatalogWrites）：重启引擎从上次真正落盘的快照恢复并保留失败提示。
func registerNativeEngine(directory string, engine *nativeEngine) {
	nativeEngineRegistry.Lock()
	if nativeEngineRegistry.byDirectory == nil {
		nativeEngineRegistry.byDirectory = map[string][]*nativeEngine{}
	}
	engines := nativeEngineRegistry.byDirectory[directory]
	engines = append(engines, engine)
	nativeEngineRegistry.byDirectory[directory] = engines
	nativeEngineRegistry.Unlock()
	for _, previous := range engines[:len(engines)-1] {
		if previous != engine {
			// 旧引擎退休：待写快照先落盘，之后它的变更直接同步写，
			// 不再进合并窗（否则旧快照可能晚到一步把新引擎的数据盖回去）。
			previous.retired.Store(true)
			previous.stopCatalogWrites()
			// 跳过预设/跨源映射与剧库同生命周期：换引擎前把合并窗里
			// 的待写数据冲掉，避免旧数据晚到把新引擎的目录读旧。
		}
	}
}

// flushPendingCatalogWrite 把该数据目录上待写的剧库快照落盘（读盘前调用）。
// exclude 是正在读盘的引擎自身：它的数据还在内存里，不必回写。
func flushPendingCatalogWrite(directory string, exclude *nativeEngine) {
	nativeEngineRegistry.Lock()
	engines := append([]*nativeEngine(nil), nativeEngineRegistry.byDirectory[directory]...)
	nativeEngineRegistry.Unlock()
	for _, pending := range engines {
		if pending == nil || pending == exclude {
			continue
		}
		// 不能拿着本引擎的锁去等别的引擎的锁：两个引擎同时首次加载会互等
		// （各自持锁再要对方的锁）。抢不到锁就跳过——那一侧还没落盘，
		// 读到的可能是稍旧的数据，但不会死锁。
		if !pending.mu.TryLock() {
			continue
		}
		if pending.catalogPendingQuarantined() {
			// 已写失败被放回窗口的快照不在这里复活（同 stopCatalogWrites）：
			// 正在读盘的引擎要从上次真正落盘的快照恢复。
			pending.mu.Unlock()
			continue
		}
		_ = pending.flushCatalogDiskLocked()
		pending.mu.Unlock()
	}
}

// ensureLoaded 磁盘缓存懒加载。
//
// 构造引擎时同步读 catalogs.json（体积安全阀）会把首帧前的启动链路拖长：
// 解析整份 JSON 的代价与库大小成正比，而这份数据在首页真正请求目录之前
// 用不上。改成按需加载——第一次真正访问剧库/榜单/直播/站源记录时再读。
// 语义不变：首次 cached() 依旧直接返回磁盘目录（Fresh 判定照旧）。
func (engine *nativeEngine) ensureLoaded() {
	engine.ensureSettingsLoaded()
	engine.loadOnce.Do(func() {
		if engine.downloader == nil {
			// 手工拼装的引擎（测试用）没有 downloader，只加载引擎自己的缓存。
			engine.mu.Lock()
			engine.loadCatalogCache()
			engine.loadSourceRecords()
			engine.mu.Unlock()
			return
		}
		engine.mu.Lock()
		defer engine.mu.Unlock()
		engine.downloader.loadRankingCache()
		engine.downloader.loadLiveCache()
		engine.loadCatalogCache()
		engine.loadSourceRecords()
	})
}

// ensureSettingsLoaded 只加载「网络与下载设置」这一份小文件。
// 构造引擎时（newNativeDownloads 会读一次设置）只走这条轻量路径，
// 剧库/榜单/直播/站源记录这些重缓存留到第一次真正用到时再读。
func (engine *nativeEngine) ensureSettingsLoaded() {
	engine.settingsOnce.Do(func() {
		engine.settingsMu.Lock()
		engine.loadResourceSettings()
		engine.settingsMu.Unlock()
	})
}

// cacheDir 返回封面/榜单/直播清单这些「丢了能重建」的缓存的落盘目录。
// 手工拼装的引擎（测试、老调用点）没有填 cacheDirectory，回退到数据目录，
// 与旧版行为一致。
func (engine *nativeEngine) cacheDir() string {
	if engine.cacheDirectory != "" {
		return engine.cacheDirectory
	}
	return engine.directory
}

// catalogDir 返回剧库缓存的落盘目录：始终用数据目录，不放系统缓存目录。
// 与缓存目录分开是为了「清缓存」不会删掉用户攒了几百部的剧库。
func (engine *nativeEngine) catalogDir() string {
	return engine.directory
}

// cachePath 是 cacheDir 在 Downloader 侧的对应物：榜单、直播清单这些缓存
// 由 Downloader 落盘，同样「配置了系统缓存目录就用它，否则跟着数据目录」。
func (cfg Config) cachePath() string {
	if cfg.cacheDir != "" {
		return cfg.cacheDir
	}
	return cfg.dataDir
}

// nativeCacheArtifacts 是全部可以整体丢弃重建的缓存产物：封面目录与几份
// JSON 快照。用户「清除缓存」清的就是这些，因此它们跟着系统缓存目录走。
var nativeCacheArtifacts = []string{"covers-v1", "catalogs.json", "rankings.json", "live_cache.json", "calendar-v1.json"}

// nativeMoveLegacyCache 把旧版落在数据目录里的缓存产物搬到系统缓存目录。
// 只在两个目录不同、且目标还不存在时搬；下载、追剧、设置这类用户数据一律
// 不碰。搬迁失败既不回滚也不报错——缓存本来就可重建，最坏是重新拉一遍。
func nativeMoveLegacyCache(dataDir, cacheDir string) {
	if dataDir == "" || cacheDir == "" || filepath.Clean(dataDir) == filepath.Clean(cacheDir) {
		return
	}
	for _, name := range nativeCacheArtifacts {
		source := filepath.Join(dataDir, name)
		if _, err := os.Stat(source); err != nil {
			continue
		}
		target := filepath.Join(cacheDir, name)
		if _, err := os.Stat(target); err == nil {
			continue
		}
		if os.Rename(source, target) == nil {
			continue
		}
		// 跨分区（数据目录与缓存目录不在同一个卷）时 rename 会失败，
		// 退化成复制；原文件留给系统的「清除数据」去回收。
		nativeCopyCacheArtifact(source, target)
	}
}

// nativeMoveCatalogToData 把剧库从系统缓存目录搬回数据目录。
// 剧库是「长久本地缓存」的主体：系统「清除缓存」会直接删掉 cache 目录，
// 几百部剧要在下次冷启动全量重拉。数据目录与下载/追剧同源，不会被系统回收。
// 只搬 catalogs.json；封面、榜单、直播清单这些可重建内容仍留在缓存目录。
func nativeMoveCatalogToData(cacheDir, dataDir string) {
	if cacheDir == "" || dataDir == "" || filepath.Clean(cacheDir) == filepath.Clean(dataDir) {
		return
	}
	source := filepath.Join(cacheDir, "catalogs.json")
	if _, err := os.Stat(source); err != nil {
		return
	}
	target := filepath.Join(dataDir, "catalogs.json")
	if _, err := os.Stat(target); err == nil {
		return
	}
	if os.Rename(source, target) == nil {
		return
	}
	// 跨分区时 rename 会失败，退化成复制；旧文件留给系统缓存回收。
	nativeCopyCacheArtifact(source, target)
}

// nativeCopyCacheArtifact 是 nativeMoveLegacyCache 的复制兜底。
func nativeCopyCacheArtifact(source, target string) {
	info, err := os.Stat(source)
	if err != nil {
		return
	}
	if !info.IsDir() {
		if data, readErr := os.ReadFile(source); readErr == nil {
			_ = writeNativeCacheFile(target, data)
		}
		return
	}
	_ = filepath.WalkDir(source, func(path string, entry os.DirEntry, walkErr error) error {
		if walkErr != nil {
			return nil
		}
		relative, relErr := filepath.Rel(source, path)
		if relErr != nil {
			return nil
		}
		destination := filepath.Join(target, relative)
		if entry.IsDir() {
			_ = os.MkdirAll(destination, 0700)
			return nil
		}
		if data, readErr := os.ReadFile(path); readErr == nil {
			_ = writeNativeCacheFile(destination, data)
		}
		return nil
	})
}

// newNativeEngine 建引擎。cache 可选（移植自上游 4e26845）：给了就把封面、
// 剧库、榜单这些可重建的缓存放到系统缓存目录，用户「清除缓存」能一次清干净；
// 不给（测试与旧调用点）时回退到数据目录，行为与旧版一致。
func newNativeEngine(directory string, cache ...string) (*nativeEngine, error) {
	if !filepath.IsAbs(directory) {
		return nil, errors.New("应用数据目录无效")
	}
	if err := os.MkdirAll(directory, 0700); err != nil {
		return nil, err
	}
	provider.SetStore(fileStore{dir: filepath.Join(directory, "provider")})
	cacheDirectory := directory
	if len(cache) > 0 && strings.TrimSpace(cache[0]) != "" {
		if !filepath.IsAbs(cache[0]) {
			return nil, errors.New("应用缓存目录无效")
		}
		cacheDirectory = filepath.Clean(cache[0])
		if err := os.MkdirAll(cacheDirectory, 0700); err != nil {
			return nil, err
		}
		nativeMoveLegacyCache(directory, cacheDirectory)
		// 剧库改为长久保存：从旧的系统缓存目录搬回数据目录。
		nativeMoveCatalogToData(cacheDirectory, directory)
	}
	// 上次运行学到的优选域名先播种进包级表，随后 providerHostsSeed 交给新引擎；
	// 远程 sourceConfig.providerHosts 到达时仍会整表替换（远程优先）。
	seedProviderHostsFromDisk(directory)
	cfg := defaultConfig()
	cfg.dataDir = directory
	cfg.cacheDir = cacheDirectory
	router := &proxyRouter{}
	d := &Downloader{cfg: cfg, providerHosts: providerHostsSeed(), proxyRouter: router,
		limiter: newRequestLimiter(3, 250*time.Millisecond), diagnostics: newDiagnosticLog(directory)}
	transport := http.DefaultTransport.(*http.Transport).Clone()
	transport.TLSClientConfig = &tls.Config{MinVersion: tls.VersionTLS12}
	transport.MaxIdleConnsPerHost = 8
	transport.ResponseHeaderTimeout = 20 * time.Second
	transport.Proxy = router.proxy
	cdn := newCDNTransport(transport, newDNSResolver(transport))
	d.client = &http.Client{Transport: newHuangguoBrowserTransport(cdn, d), Timeout: 45 * time.Second,
		CheckRedirect: func(request *http.Request, via []*http.Request) error {
			if len(via) >= 10 {
				return errors.New("站源重定向次数过多")
			}
			return nil
		}}
	engine := &nativeEngine{downloader: d, directory: directory, cacheDirectory: cacheDirectory,
		catalogs: map[string][]nativeDrama{}, catalogStates: map[string]nativeCatalogState{}}
	engine.covers = newNativeCoverCache(cacheDirectory, d)
	engine.downloads = newNativeDownloads(engine)
	registerNativeEngine(directory, engine)
	// 加载运行时站源模块（<数据目录>/modules）。模块不在安装包里，改源只需换
	// 模块文件，不必重新发版；加载失败不阻塞引擎（坏模块直接跳过）。
	// 内置模块（bundled）随包发布：首次启动自动安装，版本更高时自动升级，
	// 用户卸载过的内置模块不再自动装回。
	moduleRoot := filepath.Join(directory, "modules")
	if jsModuleBundledEnabled {
		_, _ = installBundledJSModules(moduleRoot)
	}
	_, _ = RegisterJSModules(d, moduleRoot)
	return engine, nil
}

func NativeRequest(raw string) (result string) {
	defer func() {
		if recover() != nil {
			result = `{"ok":false,"error":"本地核心处理失败，请重试"}`
		}
	}()
	var input nativeInput
	if len(raw) > 1<<20 || json.Unmarshal([]byte(raw), &input) != nil {
		return `{"ok":false,"error":"请求格式无效"}`
	}
	data, err := nativeDispatch(input)
	envelope := map[string]any{"ok": err == nil}
	if err != nil {
		envelope["error"] = friendlyErrorText(err)
		if errors.Is(err, errNativeLocalFile) {
			envelope["code"] = "local_media"
		}
		var backoff *requestBackoff
		if errors.As(err, &backoff) {
			envelope["code"] = "source_blocked"
			envelope["retryAt"] = backoff.until
		}
		source := canonicalProviderSource(input.Source)
		if source == "" {
			source = sourceFromDramaID(input.Drama.ID)
		}
		if !errors.Is(err, context.Canceled) && (input.Action == "catalog" || input.Action == "detail" || input.Action == "resolve") {
			nativeState.Lock()
			engine := nativeState.engine
			nativeState.Unlock()
			if engine != nil && nativeSourceAvailable(source) {
				engine.changeSourceRecord(source, func(record *nativeSourceRecord) {
					record.Error = friendlyErrorText(err)
					if backoff != nil {
						record.RetryAt = backoff.until
					}
					if !record.Running {
						record.Stage, record.FinishedAt = "访问失败", time.Now()
					}
				})
			}
		}
	} else {
		envelope["data"] = data
	}
	body, marshalErr := json.Marshal(envelope)
	if marshalErr != nil {
		return `{"ok":false,"error":"无法读取站源返回的数据"}`
	}
	return string(body)
}

func nativeDispatch(input nativeInput) (any, error) {
	if err := nativeAuthorizeInput(input); err != nil {
		return nil, err
	}
	nativeState.Lock()
	if input.Action == "initialize" {
		if nativeState.engine == nil {
			engine, err := newNativeEngine(input.Directory, input.Cache)
			if err != nil {
				nativeState.Unlock()
				return nil, err
			}
			nativeState.engine = engine
		}
		nativeState.Unlock()
		return map[string]any{"version": "0.2.94", "standalone": true}, nil
	}
	engine := nativeState.engine
	nativeState.Unlock()
	if engine == nil {
		return nil, errors.New("应用核心尚未就绪，请重新打开应用")
	}
	// 磁盘缓存懒加载：第一次真正用到时再读盘（首帧不必等整份剧库 JSON）。
	// flush 只冲刷合并窗里已有的待写快照，不必为此把整份目录读进内存。
	// modules/moduleInfos 只读模块注册表，不碰剧库/榜单/直播缓存——启动链路
	// 恰好会先调 modules 拉模块清单，放行会把整份剧库 JSON 的读盘提前到首帧前。
	if input.Action != "flush" && input.Action != "modules" && input.Action != "moduleInfos" {
		engine.ensureLoaded()
	}
	duration := 60 * time.Second
	if input.Action == "moveDownloads" {
		duration = 10 * time.Minute
	} else if input.Action == "cacheDownloadDanmaku" {
		// 整集弹幕逐页拉取（页间限速），给足两分钟。
		duration = 2 * time.Minute
	} else if input.Action == "danmaku" {
		duration = 10 * time.Second
	} else if input.Action == "preload" {
		duration = 15 * time.Second
	} else if input.Action == "webdav" {
		duration = 3 * time.Minute
	}
	ctx, cancel := context.WithTimeout(context.Background(), duration)
	defer cancel()
	if input.Action == "danmaku" || input.Action == "preload" || input.Action == "prepareHandoff" || input.Session != "" && (input.Action == "catalog" || input.Action == "categories" || input.Action == "suggestions" || input.Action == "recommendations" || input.Action == "metadata") {
		work, finish, err := engine.beginRead(ctx, input)
		if err != nil {
			return nil, err
		}
		defer finish()
		ctx = work
	}
	switch input.Action {
	case "modules":
		// 包一层 items：Dart 侧的 _call 只接受对象载荷。
		return map[string]any{"items": engine.nativeJSModuleList()}, nil
	case "moduleInfos":
		// 已装模块详情（含加载失败原因、是否内置、已装版本）。
		items, err := engine.nativeJSModuleInfos()
		if err != nil {
			return nil, err
		}
		return map[string]any{"items": items}, nil
	case "moduleStore":
		// 在线模块商店：内置项 + 联网索引。联网失败时仍返回内置项。
		return engine.jsModuleStore(ctx)
	case "prepareModule":
		// 安装前预检：返回域名/功能/限制级/是否覆盖，并暂存安装包。
		return engine.nativeJSModulePrepare(ctx, input.Command, input.Address, input.Source)
	case "installModule":
		return engine.nativeJSModuleInstallToken(ctx, input.Command)
	case "installModuleOnline":
		// 在线安装：预检（含索引校验）→ 直接安装，商店里已展示过信息。
		info, err := engine.nativeJSModulePrepare(ctx, "", "", input.Command)
		if err != nil {
			return nil, err
		}
		return engine.nativeJSModuleInstallToken(ctx, info.Token)
	case "installModuleAddress":
		// 从地址安装（第三方模块直链），与在线索引、本地 zip 并列。
		info, err := engine.nativeJSModulePrepare(ctx, "", input.Address, "")
		if err != nil {
			return nil, err
		}
		return engine.nativeJSModuleInstallToken(ctx, info.Token)
	case "uninstallModule":
		return engine.nativeJSModuleUninstall(input.Command)
	case "lan":
		return engine.nativeLAN(ctx, input.Command, input.LAN)
	case "webdav":
		return nativeWebDAV(ctx, input.Command, input.WebDAV)
	case "updateSystemProxy":
		return true, engine.updateSystemProxy(input.SystemProxy)
	case "resourceSettings":
		return engine.resourceSettings(), nil
	case "streamStats":
		// 播放页状态栏的「网速」读数：本机代理转发到播放器的字节速率。
		return engine.nativeStreamStats(), nil
	case "config.source":
		return applySourceConfig(input.SourceConfig)
	case "module.gateToken":
		setJSModuleGateToken(input.GateToken)
		return true, nil
	case "module.encKey":
		// 设备派生密钥（base64 的 32 字节）；空串 = 清除。与 gateToken 成对注入。
		if raw, err := base64.StdEncoding.DecodeString(strings.TrimSpace(input.EncKey)); err == nil && len(raw) == 32 {
			setJSModuleDeviceKey(raw)
		} else {
			setJSModuleDeviceKey(nil)
		}
		return true, nil
	case "module.deviceToken":
		// 设备凭证 + 设备码（新版模块鉴权头）；任一为空 = 整对清除。
		setJSModuleDeviceToken(input.DeviceToken, input.DeviceID)
		return true, nil
	case "dongpiandi.officialOnly":
		// 官方线优先开关随内置实现删除（在线模块自行处理线路排序），空操作保持协议兼容。
		return true, nil
	case "saveResourceSettings":
		return engine.saveResourceSettings(input.Settings)
	case "controlDownloadBatch":
		return engine.downloads.controlBatchExpected(ctx, input.JobIDs, input.Command, input.ExpectedVersions)
	case "preload":
		return engine.nativePreload(ctx, input)
	case "prepareHandoff":
		return engine.nativeResolve(ctx, input)
	case "danmaku":
		return engine.nativeDanmaku(ctx, input)
	case "cancelRead":
		engine.cancelRead(input)
		return true, nil
	case "flush":
		// 落盘合并窗的强制冲刷：切后台/退出前调用，别让待写快照随进程消失。
		if err := engine.flushCatalogDisk(); err != nil {
			return nil, err
		}
		// 榜单缓存有自己的 2s 合并窗，一并冲掉。
		if engine.downloader != nil {
			engine.downloader.flushRankingCache()
		}
		return true, nil
	case "recommendations":
		return engine.nativeRecommendations(ctx, input)
	case "cachedRecommendations":
		return engine.cachedRecommendations(firstNonEmpty(input.Source, sourceHongguo), input.Category)
	case "rankingBoards":
		boards := []rankingBoard{}
		for _, board := range rankingBoards {
			if nativeSourceAvailable(board.Source) {
				boards = append(boards, board)
			}
		}
		return map[string]any{"items": boards}, nil
	case "rankings":
		return engine.nativeRanking(ctx, input)
	case "live.channels":
		return engine.nativeLive(ctx, input)
	case "live.epg":
		return engine.nativeLiveEpg(ctx, input)
	case "suggestions":
		// 搜索建议词库固定来自红果：Dart 桥接的 suggestions 请求历史上不带
		// source，空源会让 moduleCapabilityProvider 落空、建议恒为空列表。
		// 与 cachedRecommendations 同模式，空源兜底到 sourceHongguo。
		items, err := engine.suggestions(ctx, firstNonEmpty(input.Source, sourceHongguo), input.Query)
		return map[string]any{"items": items}, err
	case "suggest":
		// 带直达播放目标的搜索建议：模块提供则优先走模块，失败回落 Go。
		if suggester, ok := moduleCapabilityProvider(canonicalProviderSource(input.Source)).(moduleDirectSuggester); ok {
			items, err := suggester.ModuleDirectSuggestions(ctx, engine.downloader.host(), input.Query)
			if !errors.Is(err, errModuleCapabilityUnsupported) {
				if err != nil {
					return nil, err
				}
				return map[string]any{"items": items}, nil
			}
		}
		// 动皮地内置搜索建议已删（改由在线 JS 模块提供，模块未装时该源不可用）。
		return nil, fmt.Errorf("当前站源不支持搜索建议")
	case "downloadDirectory":
		engine.downloads.mu.Lock()
		root, leftover := engine.downloads.root, engine.downloads.migrationLeftover
		engine.downloads.mu.Unlock()
		return map[string]string{"directory": root, "leftover": leftover}, nil
	case "storage":
		return engine.storage()
	// installId：游客注册用的本机安装标识（32 位十六进制，落盘复用）。
	case "installId":
		id, err := engine.installID()
		return map[string]string{"id": id}, err
	// sourceAccount：站源账号动作（info/captcha/login/logout），原样转发给
	// 模块的 account 函数；模块没提供账号能力时报「模块未提供该能力」。
	case "sourceAccount":
		return engine.sourceAccount(ctx, canonicalProviderSource(input.Source), input.Command, input.Account)
	case "moveDownloads":
		if err := engine.moveDownloads(ctx, input.Directory); err != nil {
			return nil, err
		}
		engine.downloads.mu.Lock()
		leftover := engine.downloads.migrationLeftover
		engine.downloads.mu.Unlock()
		return map[string]string{"leftover": leftover}, nil
	case "workLease":
		count, err := engine.workLease(input.JobID, input.Command)
		return map[string]int{"count": count}, err
	case "downloads":
		// 界面每 2 秒轮询一次下载列表：内容没变时只回指纹，省掉序列化、
		// 跨语言传输与 Dart 侧重建。
		return engine.downloads.snapshotSince(input.Since)
	case "enqueueDownloads":
		added, err := engine.downloads.enqueueContext(ctx, input)
		return map[string]int{"added": added}, err
	case "controlDownloads":
		return true, engine.downloads.control(input.JobID, input.Command)
	case "cacheDownloadDanmaku":
		return engine.cacheDownloadDanmaku(ctx, input.JobID, input.DurationMS)
	case "localPlayback":
		plan, _, err := engine.downloads.localPlan(input.Drama.ID, input.Index)
		if err == nil {
			plan = engine.attachLocalPlayback(ctx, plan, input.Drama.ID, input.Index)
		}
		return plan, err
	case "catalog":
		return engine.nativeCatalog(ctx, input)
	case "cached":
		if !validNativeCategory(canonicalProviderSource(input.Source), input.Category) {
			return nil, errors.New("内容分类无效")
		}
		return engine.nativeCached(nativeCatalogKey(input.Source, input.Category, "")), nil
	case "categories":
		items, err := engine.nativeCategories(ctx, input.Source, input.Force)
		return map[string]any{"items": items}, err
	case "homeFeed":
		return engine.nativeHomeFeed(ctx, input)
	case "homeSection":
		return engine.nativeHomeSection(ctx, input)
	case "homeCalendar":
		return engine.nativeHomeCalendar(ctx, input)
	case "sourceStatus":
		return engine.sourceStatus(input.Source), nil
	case "sourceJob":
		return engine.startSourceTask(input.Source, input.Command, input.Drama)
	case "cancelSourceJob":
		return engine.cancelSourceTask(input.Source), nil
	case "cover":
		return engine.loadCover(ctx, input.Drama, input.Force)
	case "prepareCover":
		return engine.prepareCover(ctx, input.Drama)
	case "detail":
		if input.Background {
			// 后台预取：只隔离冷却表，不让位给前台。标成 backgroundCatalogKey
			// 会让预取等「前台全空闲」——滚屏时封面请求不断，预取会被饿死。
			ctx = context.WithValue(ctx, backgroundBackoffKey{}, true)
		}
		return engine.nativeDetail(ctx, input.Drama)
	case "metadata":
		return engine.nativeMetadata(ctx, input.Drama)
	// selectPlayback 必须与 resolve/fallback 同列：线路面板点选（含红果清晰度
	// 变体）走的就是它。此前这里只写了内层 if 却漏了 case 分支，请求直接落到
	// default 报「不支持的应用操作」，表现为切线一律不能播放（两个源都中）。
	case "resolve", "fallback", "selectPlayback":
		playback, finish, err := engine.nativeBeginPlayback(ctx, input.Sequence)
		if err != nil {
			return nil, err
		}
		defer finish()
		if input.Action == "fallback" {
			return engine.nativeNextPlayback(playback, input.Session)
		}
		if input.Action == "selectPlayback" {
			return engine.nativeSelectPlayback(playback, input.Session, input.Route)
		}
		return engine.nativeResolve(playback, input)
	// 线路面板按需补线：不参与 playback 序列（不取消在途解析），也
	// 不重开流会话，只读/更新当前播放会话的线路表。force 时跳过
	// 「已有官方线且线路≥2」门槛，让面板每次打开都能向模块要全表。
	case "routes":
		return engine.nativePlaybackRoutes(ctx, input.Session, input.Force)
	case "cancelPlayback":
		engine.nativeCancelPlayback(input.Sequence)
		return true, nil
	case "release":
		engine.nativeReleasePlayback(input.Session)
		return true, nil
	default:
		return nil, errors.New("不支持的应用操作")
	}
}

// applySourceConfig 应用远程下发的站源配置（app_config.json 的 sourceConfig 段，
// 由 Dart 侧拉取远程公告配置后经 config.source 转发）。校验规则：scheme 仅
// http/https、镜像去重后 1-8 个、dongpiandi 根地址为合法根、providerHosts 键
// 必须是核心已知的规范站源（拒收黄果剧/野果与未注册 provider 的榜单专用源）、
// 值为合法根地址；moduleIndexUrl/appConfigUrl 为远程配置源自建地址（置顶拉取链）；
// 任一字段非法则整段丢弃，保留当前生效值（未热更过即内置兜底）。
// 签名密钥不经此通道下发。
func applySourceConfig(config map[string]any) (any, error) {
	if len(config) == 0 {
		return map[string]any{"applied": false, "reason": "缺少 sourceConfig"}, nil
	}
	applied := 0
	if raw, ok := config["huangguoAIMirrors"]; ok {
		list, ok := raw.([]any)
		if !ok {
			return map[string]any{"applied": false, "reason": "huangguoAIMirrors 类型无效"}, nil
		}
		mirrors, ok := sanitizeSourceMirrorList(list)
		if !ok {
			return map[string]any{"applied": false, "reason": "huangguoAIMirrors 含非法地址"}, nil
		}
		setHuangguoAIMirrors(mirrors)
		applied++
	}
	if raw, ok := config["dongpiandiBaseURL"]; ok {
		// 动皮地自定义域名随内置实现删除；保留校验与计数，空操作保持协议兼容。
		text, ok := raw.(string)
		if !ok || !validSourceBaseURL(text) {
			return map[string]any{"applied": false, "reason": "dongpiandiBaseURL 非法"}, nil
		}
		applied++
	}
	// 剧果的 API 域与站点域分离（api.huangju.net vs huangju.net），站点域走
	// providerHosts["huangju"]，API 域必须单独下发，否则换域后接口全死。
	if raw, ok := config["huangjuAPIBaseURL"]; ok {
		text, ok := raw.(string)
		if !ok || !validSourceBaseURL(text) {
			return map[string]any{"applied": false, "reason": "huangjuAPIBaseURL 非法"}, nil
		}
		setHuangjuAPIBase(strings.TrimSuffix(strings.TrimSpace(text), "/"))
		applied++
	}
	if raw, ok := config["providerHosts"]; ok {
		table, ok := raw.(map[string]any)
		if !ok {
			return map[string]any{"applied": false, "reason": "providerHosts 类型无效"}, nil
		}
		hosts, ok := sanitizeProviderHosts(table)
		if !ok {
			return map[string]any{"applied": false, "reason": "providerHosts 含非法条目"}, nil
		}
		setProviderHosts(hosts)
		applied++
	}
	// 远程配置源自建地址（换源不发版）：moduleIndexUrl 置顶在线模块索引与
	// 模块文件基址，appConfigUrl 置顶弹窗/更新配置的拉取链（Dart 侧消费）。
	// 与既有字段同规则：scheme 仅 http/https、非法整段丢弃。
	if raw, ok := config["moduleIndexUrl"]; ok {
		text, ok := raw.(string)
		if !ok || !validSourceBaseURL(text) {
			return map[string]any{"applied": false, "reason": "moduleIndexUrl 非法"}, nil
		}
		setJSModuleSourceURL(text)
		applied++
	}
	if raw, ok := config["appConfigUrl"]; ok {
		text, ok := raw.(string)
		if !ok || !validSourceBaseURL(text) {
			return map[string]any{"applied": false, "reason": "appConfigUrl 非法"}, nil
		}
		if !setAppConfigSourceURL(text) {
			return map[string]any{"applied": false, "reason": "appConfigUrl 非法"}, nil
		}
		applied++
	}
	// 自定义 maccms 点播源：用户本机添加，Dart 持久化并每次全量重发；
	// 空列表语义为清空。校验/注册见 custom_sources.go。
	if raw, ok := config["customSources"]; ok {
		list, ok := raw.([]any)
		if !ok {
			return map[string]any{"applied": false, "reason": "customSources 类型无效"}, nil
		}
		if _, err := applyCustomSources(list); err != nil {
			return map[string]any{"applied": false, "reason": err.Error()}, nil
		}
		applied++
	}
	if applied == 0 {
		return map[string]any{"applied": false, "reason": "无可识别字段"}, nil
	}
	return map[string]any{"applied": true}, nil
}

func (engine *nativeEngine) nativeCatalog(ctx context.Context, input nativeInput) (nativeCatalogResult, error) {
	engine.ensureLoaded()
	source := canonicalProviderSource(input.Source)
	if !isHuangguoProviderSource(source) {
		return nativeCatalogResult{}, errors.New("请选择有效站源")
	}
	category := strings.TrimSpace(input.Category)
	if !validNativeCategory(source, category) {
		return nativeCatalogResult{}, errors.New("内容分类无效")
	}
	sort := normalizeNativeSort(input.Sort)
	cacheKey := nativeCatalogKey(source, category, sort)
	if err := ctx.Err(); err != nil {
		return nativeCatalogResult{}, err
	}
	page := max(1, input.Page)
	query := strings.TrimSpace(input.Query)
	if query == "" {
		if retried, err := engine.retryCatalogSave(); retried {
			cached := engine.nativeCached(cacheKey)
			if err != nil || len(cached.Items) > 0 {
				return cached, nil
			}
		}
	}
	if query == "" && page == 1 && !input.Force {
		if cached := engine.nativeCached(cacheKey); cached.Fresh {
			return cached, nil
		}
	}
	d := engine.downloader
	result := nativeCatalogResult{Items: []nativeDrama{}, Page: page}
	// 在线模块优先：manifest 显式声明 search 的模块用它自己的 search 导出接管在线搜索，
	// 失败回落内置 Go 直连。这样以后改站点只需更新在线模块，不用发版。
	// 只认显式声明，避免上游抄来但未验证的模块误伤既有搜索。
	// 红果 family=huangguo 不走 isDuanjuProviderSource，但在线模块同样应接管搜索。
	// 在线搜索与目录共用同一套 page/hasMore：实现 PagedSearcher 的视频源
	// 按页拉 wd 结果，未实现分页的源保持单页。不支持在线搜索的源落到下方
	// 本地剧库匹配——聚合搜索会向同类所有源发 query，抛错只会变成无意义的
	// 错误横幅，而本地筛选正是它的预期行为。
	// 笔盒是单视频源，不在 duanju provider 注册表里，走不到下面的
	// isDuanjuProviderSource 分派；漏了这条分支就会掉进末尾的本地剧库
	// 匹配，搜索词永远换不出站内结果。它的 /vod/search 与目录共用
	// page/hasMore 语义，直接按页请求。
	// 在线模块优先：manifest 显式声明 search 的模块用它自己的 search 导出接管在线搜索，
	// 失败回落下面的本地剧库匹配。这样以后改站点只需更新在线模块，不用发版。
	// 只认显式声明，避免上游抄来但未验证的模块误伤既有搜索。
	// 红果 family=huangguo 不走 isDuanjuProviderSource，但在线模块同样应接管搜索
	// （内置红果搜索已随第 64 单元迁移删除，不放行就永远只剩本地剧库匹配）。
	if query != "" && (moduleDeclaresCapability(source, "search") || source == sourceHongguo) && (isDuanjuProviderSource(source) || source == sourceHongguo) {
		items, more, warning, searchErr := d.searchDuanjuPage(ctx, source, query, page)
		if searchErr == nil {
			// 红果模块搜索会合并短剧+听书结果（听书条目 SourceID 带 book- 前缀），
			// 听书/小说链路核心侧不可用，直接滤掉，避免点开报「暂未接入章节数」。
			if source == sourceHongguo {
				kept := items[:0]
				for _, drama := range items {
					if strings.HasPrefix(drama.SourceID, "book-") {
						continue
					}
					kept = append(kept, drama)
				}
				items = kept
			}
			for _, drama := range items {
				result.Items = append(result.Items, nativeNormalize(drama))
			}
			result.HasMore = more
			result.Warning = warning
			return result, nil
		}
		// 模块搜索失败 → 落到下面的本地剧库匹配兜底。
	}
	// 黄果 AI 搜索走站点 /api/edge/request 接口（内置实现已随第 64 单元迁移删除，
	// 这里恢复直连；模块商店暂无黄果 AI 模块）。
	if query != "" && source == sourceHuangguoAI {
		items, more, err := d.searchHuangguoAI(ctx, page, query)
		if err != nil {
			return result, err
		}
		for _, drama := range items {
			result.Items = append(result.Items, nativeNormalize(drama))
		}
		result.HasMore = more
		return result, nil
	}
	if query != "" {
		engine.mu.Lock()
		items := append([]nativeDrama{}, engine.catalogs[source]...)
		engine.mu.Unlock()
		for _, item := range items {
			text := strings.ToLower(item.Title + " " + item.Description + " " + strings.Join(item.Tags, " "))
			matches := true
			for _, word := range strings.Fields(query) {
				matches = matches && strings.Contains(text, strings.ToLower(word))
			}
			if matches {
				result.Items = append(result.Items, item)
			}
		}
		result.LocalSearch = true
		return result, nil
	}
	unlock, lockErr := engine.lockSourceCatalog(ctx, source)
	if lockErr != nil {
		return nativeCatalogResult{}, lockErr
	}
	defer unlock()
	if err := ctx.Err(); err != nil {
		return result, err
	}
	var items []Drama
	var err error
	// 在线模块优先：manifest 显式声明 catalog 的模块用它的 catalogPage 接管目录，
	// 失败（空列表或报错）回落下面的内置 Go 直连。只认显式声明防止误伤未验证模块。
	// 红果模块始终导出 catalogPage 但 manifest 从未声明 catalog 主能力，内置直连
	// 已随第 64 单元迁移删除——与 nativeDetail 同口径对红果放行模块接管，
	// 否则首页旧缓存能显示、点开目录必报「请先安装对应模块」。
	moduleCatalogDeclared := moduleDeclaresCapability(source, "catalog") || source == sourceHongguo
	moduleCatalogHandled := false
	if moduleCatalogDeclared && (isDuanjuProviderSource(source) || source == sourceHongguo) {
		moduleItems, moduleMore, moduleErr := d.fetchDuanjuCatalogPage(ctx, source, page, category, sort)
		if moduleErr == nil && len(moduleItems) > 0 {
			items, result.HasMore, moduleCatalogHandled = moduleItems, moduleMore, true
		}
	}
	if !moduleCatalogHandled {
		switch source {
		default:
			_ = page
			_ = category
			_ = sort
			_ = query
			items, result.HasMore, err = nil, false, errors.New("该站源由在线模块提供，请先安装对应模块")
		
			if isDuanjuProviderSource(source) {
				items, result.HasMore, err = d.fetchDuanjuCatalogPage(ctx, source, page, category, sort)
			}
		}
	}
	if err != nil && len(items) == 0 {
		return result, err
	}
	if len(items) == 0 && page == 1 {
		return result, errors.New("站源暂未返回剧集，请稍后刷新")
	}
	if err != nil {
		result.Warning = friendlyErrorText(err)
	}
	seen := map[string]bool{}
	for _, drama := range items {
		if drama.ID == "" || seen[drama.ID] {
			continue
		}
		seen[drama.ID] = true
		result.Items = append(result.Items, nativeNormalize(drama))
	}
	engine.saveCatalogCache(cacheKey, &result)
	return result, nil
}

func (engine *nativeEngine) nativeDetail(ctx context.Context, drama nativeDrama) (any, error) {
	source, sourceID, valid := splitProviderDramaID(drama.ID)
	if !valid {
		return nil, errors.New("剧集信息无效，请刷新剧库")
	}
	var title string
	var raw Drama
	var chapters []Chapter
	var err error
	// 在线模块优先：manifest 显式声明 detail 的模块用它的 detail 导出接管详情，
	// 失败（报错或无分集）回落下面的内置 Go 直连。与 catalog 门控同口径。
	// 红果 family=huangguo 不走 isDuanjuProviderSource，但在线模块同样应接管详情。
	// 红果模块自 v1.0.4 起始终导出 detail/catalog/resolveMedia，但 manifest 从未
	// 声明这些主能力（caps 只有 search/suggestions/rankings 等），而内置 Go 直连
	// 已随第 64 单元 Rust 迁移删除——继续要求显式声明会让红果详情永远落空
	// （表现：点开剧集报「该站源暂未接入章节数」）。这里对红果放行模块接管。
	moduleDetailDeclared := moduleDeclaresCapability(source, "detail") || source == sourceHongguo
	moduleDetailHandled := false
	if moduleDetailDeclared && (isDuanjuProviderSource(source) || source == sourceHongguo) {
		moduleDrama, moduleChapters, moduleErr := engine.downloader.fetchDuanjuDetail(ctx, source, sourceID)
		if moduleErr == nil && len(moduleChapters) > 0 {
			raw, chapters, moduleDetailHandled = moduleDrama, moduleChapters, true
		}
	}
	if !moduleDetailHandled {
		switch source {
		case sourceCloudFront:
			raw, chapters, err = engine.downloader.fetchLegacyDetail(ctx, sourceID)
		default:
			if isDuanjuProviderSource(source) {
				raw, chapters, err = engine.downloader.fetchDuanjuDetail(ctx, source, sourceID)
				break
			}
			title, chapters, err = engine.downloader.GetHuangguoChapters(ctx, source, sourceID)
		}
	}
	if err != nil {
		return nil, err
	}
	if len(chapters) == 0 {
		return nil, errors.New("该剧暂时没有可播放的分集")
	}
	if title != "" && title != "短剧" {
		drama.Title = title
	}
	if raw.ID == drama.ID {
		drama = mergeNativeDrama(drama, nativeNormalize(raw))
	}
	drama.Source, drama.SourceID, drama.Episodes = source, sourceID, len(chapters)
	warning := ""
	if err := engine.saveDetailMetadata(drama); err != nil {
		warning = err.Error()
	}
	return map[string]any{"drama": drama, "chapters": chapters, "warning": warning}, nil
}

func (engine *nativeEngine) nativeResolve(ctx context.Context, input nativeInput) (nativePlan, error) {
	if _, _, valid := splitProviderDramaID(input.Drama.ID); !valid {
		return nativePlan{}, errors.New("剧集信息无效")
	}
	if !input.Force && engine.downloads != nil {
		if plan, found, err := engine.downloads.localPlan(input.Drama.ID, input.Index); found || err != nil {
			if input.Action != "prepareHandoff" || !errors.Is(err, errNativeLocalFile) {
				if err == nil {
					plan = engine.attachLocalPlayback(ctx, plan, input.Drama.ID, input.Index)
				}
				return plan, err
			}
		}
	}
	task := Task{DramaID: input.Drama.ID, DramaTitle: input.Drama.Title, Chapter: input.Chapter, Index: input.Index}
	media, err := engine.nativeResolveMedia(ctx, task, input)
	if err != nil {
		return nativePlan{}, err
	}
	choice := nativePlaybackChoices(media, input.Quality)
	choice.task = task
	// CDN 直链多带短时效签名，播放中途过期时由本机流代理回调这里重新
	// 解析并热替换地址，播放器无感知（见 nativeForward / nativeRenewAsset）。
	choice.refresher = func(ctx context.Context) (providerMedia, error) {
		renewTask := Task{DramaID: input.Drama.ID, DramaTitle: input.Drama.Title, Chapter: input.Chapter, Index: input.Index}
		return engine.downloader.resolveProviderMedia(ctx, renewTask)
	}
	// 弹幕标识：模块站源优先由模块给出（模块没提供则用内置推导）。
	danmakuSource, series, video, valid := danmakuPlaybackIDs(task)
	if danmaku, ok := moduleCapabilityProvider(canonicalProviderSource(task.Chapter.Source)).(moduleDanmakuProvider); ok {
		if moduleSeries, moduleVideo, moduleOK := danmaku.ModuleDanmakuIDs(ctx, engine.downloader.host(), task); moduleOK {
			danmakuSource, series, video, valid = canonicalProviderSource(task.Chapter.Source), moduleSeries, moduleVideo, true
		}
	}
	if valid {
		choice.danmakuSource, choice.danmakuSeries, choice.danmakuVideo = danmakuSource, series, video
		// 真果·鉴的剧集维度弹幕 ID 恰好也是详情 ID，顺手查社区跳过预设
		//（详情/线路刷新拉取时已写入缓存，这里只读不打网络）。模块接管时
		// 优先由模块给出预设，失败回落 Go 缓存。
		if danmakuSource == sourceDongpiandi {
			if preset, ok := moduleCapabilityProvider(canonicalProviderSource(task.Chapter.Source)).(moduleSkipPresetProvider); ok {
				if introSec, outroSec, presetOK := preset.ModuleSkipPreset(ctx, engine.downloader.host(), task); presetOK {
					choice.skipIntro, choice.skipOutroFromEnd = introSec, outroSec
				}
			}
		}
		// 动皮地内置跳过预设缓存已删（改由在线 JS 模块提供，模块未装时无预设）。
	}
	return engine.nativeOpenPlayback(ctx, choice)
}

// nativeResolveCacheTTL 是解析结果的缓存时长。短时效签名地址过期后会
// 由本机流代理的重签路径兜底，缓存只影响「同一集短时间内重复解析」。
const nativeResolveCacheTTL = 5 * time.Minute

// nativeResolveCacheLimit 解析结果的内存条目上限（每条约含一个媒体 URL 切片）。
const nativeResolveCacheLimit = 64

// nativeResolveMedia 解析媒体信息，命中 5 分钟缓存则直接复用。
func (engine *nativeEngine) nativeResolveMedia(ctx context.Context, task Task, input nativeInput) (providerMedia, error) {
	key := nativeResolveCacheKey(task, input)
	if !input.Force && key != "" {
		engine.resolveCacheMu.Lock()
		if engine.resolveCache != nil {
			if entry, found := engine.resolveCache[key]; found && time.Now().Before(entry.expireAt) {
				engine.resolveCacheMu.Unlock()
				return entry.media, nil
			}
			delete(engine.resolveCache, key)
		}
		engine.resolveCacheMu.Unlock()
	}
	media, err := engine.downloader.resolveProviderMedia(ctx, task)
	if err != nil {
		return providerMedia{}, err
	}
	if key != "" {
		engine.resolveCacheMu.Lock()
		if engine.resolveCache == nil {
			engine.resolveCache = map[string]nativeResolveCacheEntry{}
		}
		// 容量上限：此前只有同 key 过期才删，换剧/换清晰度会无限累积
		// （每条含 providerMedia 与 URL 切片）。超限时先清过期，再任意逐出一条。
		if len(engine.resolveCache) >= nativeResolveCacheLimit {
			now := time.Now()
			for staleKey, entry := range engine.resolveCache {
				if now.After(entry.expireAt) {
					delete(engine.resolveCache, staleKey)
				}
			}
			if len(engine.resolveCache) >= nativeResolveCacheLimit {
				for oldKey := range engine.resolveCache {
					delete(engine.resolveCache, oldKey)
					break
				}
			}
		}
		engine.resolveCache[key] = nativeResolveCacheEntry{media: media, expireAt: time.Now().Add(nativeResolveCacheTTL)}
		engine.resolveCacheMu.Unlock()
	}
	return media, nil
}

// nativeResolveCacheKey 生成解析缓存键；无法稳定标识时返回空串（不缓存）。
func nativeResolveCacheKey(task Task, input nativeInput) string {
	// 已切 Rust（portapi-runtime-hosts-rs）：行为以迁移期对拍用例为准；Go 原实现随切换删除。
	raw, err := json.Marshal(task)
	if err != nil {
		return ""
	}
	out := rustRuntimeHosts.PortNativeResolveCacheKey(string(raw), input.Quality)
	if strings.HasPrefix(out, "ERR:") {
		return ""
	}
	return out
}
