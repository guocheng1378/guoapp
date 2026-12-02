package provider

import (
	"context"
	"time"
)

type Category string

const (
	CategoryShortDrama Category = "shortDrama"
	CategoryVideo      Category = "video"
	CategoryAdult      Category = "adult"
)

type Family string

const (
	FamilyDuanju   Family = "duanju"
	FamilyHuangguo Family = "huangguo"
)

type Spec struct {
	ID       string
	Name     string
	Base     string
	Kind     string
	Agent    string
	Referer  string
	Headers  map[string]string // 自定义站源的 UA/防盗链头，随每个 Request 下发
	Category Category
	Family   Family
	Searcher bool
	Paged    bool
	Browser  bool
}

type Provider interface {
	Spec() Spec
}

type Cataloguer interface {
	Provider
	Categories(ctx context.Context, host Host) ([]CatalogCategory, error)
	CatalogPage(ctx context.Context, host Host, page int, category, query string) ([]Drama, bool, error)
}

// CatalogSorter 是目录排序的可选扩展：实现的源在目录请求里携带服务端排序参数，
// 让「热度/最新」等排序作用在源站全量数据上（而非客户端已加载的分页片段）。
// sort 词表沿用客户端 CatalogSort 枚举名：heat、views、date；空串表示源站顺序。
// 只实现 Cataloguer 的源不受影响，调度层会自动回退到 CatalogPage + 客户端排序。
type CatalogSorter interface {
	Provider
	CatalogPageSorted(ctx context.Context, host Host, page int, category, sort string) ([]Drama, bool, error)
}

type Detailer interface {
	Provider
	Detail(ctx context.Context, host Host, sourceID string) (Drama, []Chapter, error)
}

type Searcher interface {
	Provider
	Search(ctx context.Context, host Host, query string) ([]Drama, error)
}

// PagedSearcher 是在线搜索分页的可选扩展：调度层把页码直接透传给源，
// hasMore 由源站总页数决定，使搜索与目录共用同一套上拉加载语义。
// 只实现 Searcher 的源仍按单页处理（hasMore=false），不会反复请求第一页。
type PagedSearcher interface {
	Provider
	SearchPage(ctx context.Context, host Host, query string, page int) ([]Drama, bool, error)
}

// WarningSearcher 是搜索带警告的可选扩展（上游 SearchWithWarning）：源站
// 部分结果失败时把原因带回界面，而不是整页报错或静默丢结果。
type WarningSearcher interface {
	Provider
	SearchPageWithWarning(ctx context.Context, host Host, query string, page int) ([]Drama, bool, string, error)
}

type Prober interface {
	Provider
	Probe(ctx context.Context, host Host) (string, error)
}

// MediaCredentials 是随媒体结果透传的播放凭证（CloudFront 签名 Cookie 等）。
// 独立定义在 provider 包：core 的凭证类型绑定 net/http 附加语义，这里只做
// 数据承载，模块 → 独立包 → core 的逐层转换由 core 侧完成。
type MediaCredentials struct {
	Cookie    string
	Origin    string
	Referer   string
	UserAgent string
	// ExpiresMs 为凭证过期时刻（Unix 毫秒）；0 表示未知，不参与过期判断。
	ExpiresMs int64
	// OmitFetchMetadata：该媒体的请求不带 Sec-Fetch-Mode/Dest 头（个别 CDN
	// 见到这类头直接断连）。
	OmitFetchMetadata bool
}

type Media struct {
	URL      string
	Referer  string
	Duration time.Duration
	Playlist string
	HLSKey   []byte
	CENCKey  []byte
	Quality  int
	// Label/Official：线路名与官方线标记（可选，目前只有真果·鉴的票据线
	// 会带）。零值不影响其它站源；此前缺这两个字段导致起播线路表丢线路名。
	Label    string
	Official bool
	// Credentials：模块返回的播放凭证。此前该字段在 Media 上无处安放，
	// 模块明明返回了签名 Cookie，转换链却把它整个丢掉——检测步与播放
	// 会话取分型列表/分片时无 Cookie 可附，被防盗链 CDN 判 403 MissingKey。
	Credentials *MediaCredentials
	Variants    []Media
}

type MediaResolver interface {
	Provider
	ResolveMedia(ctx context.Context, host Host, task Task) (Media, error)
}

// Ranker 是榜单的可选扩展：实现的源在榜单页直接提供按服务端排序的条目，
// 由 core 的 fetchProviderRankingPage 统一收口（落盘/缓存/在途去重复用同一套）。
type Ranker interface {
	Provider
	RankingPage(ctx context.Context, host Host, path string, page int) ([]Drama, error)
}

type Config struct {
	Hosts map[string]string
}
