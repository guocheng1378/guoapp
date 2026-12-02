module duanjuapp/native

go 1.26.0

require (
	github.com/bogdanfinn/fhttp v0.6.9
	github.com/bogdanfinn/tls-client v1.16.0
	github.com/dop251/goja v0.0.0-20261116234614-2eded47d7035
	golang.org/x/net v0.48.0
	golang.org/x/sys v0.39.0
	golang.org/x/text v0.43.0
)

require (
	github.com/andybalholm/brotli v1.2.0 // indirect
	github.com/bdandy/go-errors v1.2.2 // indirect
	github.com/bdandy/go-socks4 v1.2.3 // indirect
	github.com/bogdanfinn/quic-go-utls v1.0.10-utls // indirect
	github.com/bogdanfinn/utls v1.7.8-barnius // indirect
	github.com/bogdanfinn/websocket v1.5.6-barnius // indirect
	github.com/cloudflare/circl v1.6.2 // indirect
	github.com/dlclark/regexp2/v2 v2.11.0 // indirect
	github.com/go-sourcemap/sourcemap v2.1.3+incompatible // indirect
	github.com/google/pprof v0.0.0-20230207041349-798e818bf904 // indirect
	github.com/klauspost/compress v1.18.2 // indirect
	github.com/quic-go/qpack v0.6.0 // indirect
	github.com/tam7t/hpkp v0.0.0-20160821193359-2b70b4024ed5 // indirect
	golang.org/x/crypto v0.46.0 // indirect
)

require rust-anything.local/portapi_catalog_key_rs v0.0.0

replace rust-anything.local/portapi_catalog_key_rs => ./rust/portapi-catalog-key-rs/go

require (
	rust-anything.local/portapi_catalog_merge_rs v0.0.0
	rust-anything.local/portapi_cluster_b_rs v0.0.0
	rust-anything.local/portapi_config_source_rs v0.0.0
	rust-anything.local/portapi_core_misc_rs v0.0.0
	rust-anything.local/portapi_custom_sources_rs v0.0.0
	rust-anything.local/portapi_danmaku_page_rs v0.0.0
	rust-anything.local/portapi_danmaku_rs v0.0.0
	rust-anything.local/portapi_download_hls_rs v0.0.0
	rust-anything.local/portapi_downloads_rs v0.0.0
	rust-anything.local/portapi_drpy_parse_rs v0.0.0
	rust-anything.local/portapi_drpy_rule_rs v0.0.0
	rust-anything.local/portapi_duanju_rs v0.0.0
	rust-anything.local/portapi_jsmanifest_rs v0.0.0
	rust-anything.local/portapi_legacy_rs v0.0.0
	rust-anything.local/portapi_live_aux_rs v0.0.0
	rust-anything.local/portapi_live_parse_rs v0.0.0
	rust-anything.local/portapi_liveepg_rs v0.0.0
	rust-anything.local/portapi_maccmsapi_rs v0.0.0
	rust-anything.local/portapi_misc_small2_rs v0.0.0
	rust-anything.local/portapi_misc_small3_rs v0.0.0
	rust-anything.local/portapi_misc_small_rs v0.0.0
	rust-anything.local/portapi_net_misc_rs v0.0.0
	rust-anything.local/portapi_rankings_douban_rs v0.0.0
	rust-anything.local/portapi_rankings_huangdou_rs v0.0.0
	rust-anything.local/portapi_runtime_normalize_rs v0.0.0
	rust-anything.local/portapi_categories_rs v0.0.0
	rust-anything.local/portapi_runtime_hosts_rs v0.0.0
	rust-anything.local/portapi_netlimit_rs v0.0.0
	rust-anything.local/portapi_runtime_rs v0.0.0
	rust-anything.local/portapi_sort_rs v0.0.0
	rust-anything.local/portapi_stream_cache_rs v0.0.0
	rust-anything.local/portapi_stream_rewrite_rs v0.0.0
	rust-anything.local/portapi_stream_rs v0.0.0
	rust-anything.local/portapi_suggest_rs v0.0.0
	rust-anything.local/portapi_webdav_rs v0.0.0
	rust-anything.local/portapi_xbpq_dom_rs v0.0.0
	rust-anything.local/portapi_xbpq_maccms_rs v0.0.0
	rust-anything.local/portapi_xbpq_rs v0.0.0
	rust-anything.local/portapi_drpy_rs v0.0.0
	rust-anything.local/portapi_drpy_source_rs v0.0.0
	rust-anything.local/portapi_playback_routes_rs v0.0.0
	rust-anything.local/portapi_models_rs v0.0.0
	rust-anything.local/portapi_rankings_hongguo_rs v0.0.0
	rust-anything.local/portapi_heif_rs v0.0.0
	rust-anything.local/portapi_cover_rs v0.0.0
	rust-anything.local/portapi_hongguo_rs v0.0.0
)

replace rust-anything.local/portapi_build_rs => ./rust/portapi-build-rs/go

replace rust-anything.local/portapi_catalog_merge_rs => ./rust/portapi-catalog-merge-rs/go

replace rust-anything.local/portapi_categories_rs => ./rust/portapi-categories-rs/go

replace rust-anything.local/portapi_cluster_b_rs => ./rust/portapi-cluster-b-rs/go

replace rust-anything.local/portapi_config_source_rs => ./rust/portapi-config-source-rs/go

replace rust-anything.local/portapi_core_misc_rs => ./rust/portapi-core-misc-rs/go

replace rust-anything.local/portapi_custom_sources_rs => ./rust/portapi-custom-sources-rs/go

replace rust-anything.local/portapi_danmaku_rs => ./rust/portapi-danmaku-rs/go

replace rust-anything.local/portapi_download_hls_rs => ./rust/portapi-download-hls-rs/go

replace rust-anything.local/portapi_downloads_rs => ./rust/portapi-downloads-rs/go

replace rust-anything.local/portapi_drpy_parse_rs => ./rust/portapi-drpy-parse-rs/go

replace rust-anything.local/portapi_drpy_rule_rs => ./rust/portapi-drpy-rule-rs/go

replace rust-anything.local/portapi_duanju_rs => ./rust/portapi-duanju-rs/go

replace rust-anything.local/portapi_jsmanifest_rs => ./rust/portapi-jsmanifest-rs/go

replace rust-anything.local/portapi_live_aux_rs => ./rust/portapi-live-aux-rs/go

replace rust-anything.local/portapi_live_parse_rs => ./rust/portapi-live-parse-rs/go

replace rust-anything.local/portapi_liveepg_rs => ./rust/portapi-liveepg-rs/go

replace rust-anything.local/portapi_maccmsapi_rs => ./rust/portapi-maccmsapi-rs/go

replace rust-anything.local/portapi_legacy_rs => ./rust/portapi-legacy-rs/go

replace rust-anything.local/portapi_danmaku_page_rs => ./rust/portapi-danmaku-page-rs/go

replace rust-anything.local/portapi_misc_small_rs => ./rust/portapi-misc-small-rs/go

replace rust-anything.local/portapi_misc_small2_rs => ./rust/portapi-misc-small2-rs/go

replace rust-anything.local/portapi_misc_small3_rs => ./rust/portapi-misc-small3-rs/go

replace rust-anything.local/portapi_net_misc_rs => ./rust/portapi-net-misc-rs/go

replace rust-anything.local/portapi_rankings_douban_rs => ./rust/portapi-rankings-douban-rs/go

replace rust-anything.local/portapi_rankings_huangdou_rs => ./rust/portapi-rankings-huangdou-rs/go

replace rust-anything.local/portapi_runtime_normalize_rs => ./rust/portapi-runtime-normalize-rs/go

replace rust-anything.local/portapi_runtime_rs => ./rust/portapi-runtime-rs/go

replace rust-anything.local/portapi_sort_rs => ./rust/portapi-sort-rs/go

replace rust-anything.local/portapi_stream_cache_rs => ./rust/portapi-stream-cache-rs/go

replace rust-anything.local/portapi_stream_rewrite_rs => ./rust/portapi-stream-rewrite-rs/go

replace rust-anything.local/portapi_stream_rs => ./rust/portapi-stream-rs/go

replace rust-anything.local/portapi_suggest_rs => ./rust/portapi-suggest-rs/go

replace rust-anything.local/portapi_webdav_rs => ./rust/portapi-webdav-rs/go

replace rust-anything.local/portapi_xbpq_dom_rs => ./rust/portapi-xbpq-dom-rs/go

replace rust-anything.local/portapi_xbpq_maccms_rs => ./rust/portapi-xbpq-maccms-rs/go

replace rust-anything.local/portapi_xbpq_rs => ./rust/portapi-xbpq-rs/go

require (
	rust-anything.local/portapi_jsmodule_rs v0.0.0
	rust-anything.local/portapi_lan_rs v0.0.0
	rust-anything.local/portapi_stream_diag_rs v0.0.0
)

replace rust-anything.local/portapi_jsmodule_rs => ./rust/portapi-jsmodule-rs/go

replace rust-anything.local/portapi_lan_rs => ./rust/portapi-lan-rs/go

replace rust-anything.local/portapi_stream_diag_rs => ./rust/portapi-stream-diag-rs/go

require rust-anything.local/portapi_helpers_rs v0.0.0

replace rust-anything.local/portapi_helpers_rs => ./rust/portapi-helpers-rs/go

require (
	rust-anything.local/portapi_proxy_rs v0.0.0
	rust-anything.local/portapi_html_entity_rs v0.0.0
	rust-anything.local/portapi_cenc_rs v0.0.0
	rust-anything.local/portapi_html_parser_rs v0.0.0
	rust-anything.local/portapi_html_tokenizer_rs v0.0.0
	rust-anything.local/portapi_sources_rs v0.0.0
)

replace rust-anything.local/portapi_proxy_rs => ./rust/portapi-proxy-rs/go

replace rust-anything.local/portapi_html_entity_rs => ./rust/portapi-html-entity-rs/go

replace rust-anything.local/portapi_cenc_rs => ./rust/portapi-cenc-rs/go

replace rust-anything.local/portapi_html_parser_rs => ./rust/portapi-html-parser-rs/go

replace rust-anything.local/portapi_html_tokenizer_rs => ./rust/portapi-html-tokenizer-rs/go

replace rust-anything.local/portapi_sources_rs => ./rust/portapi-sources-rs/go

replace rust-anything.local/portapi_hongguo_rs => ./rust/portapi-hongguo-rs/go

replace rust-anything.local/portapi_cover_rs => ./rust/portapi-cover-rs/go

replace rust-anything.local/portapi_heif_rs => ./rust/portapi-heif-rs/go
replace rust-anything.local/portapi_rankings_hongguo_rs => ./rust/portapi-rankings-hongguo-rs/go
replace rust-anything.local/portapi_drpy_rs => ./rust/portapi-drpy-rs/go
replace rust-anything.local/portapi_drpy_source_rs => ./rust/portapi-drpy-source-rs/go
replace rust-anything.local/portapi_playback_routes_rs => ./rust/portapi-playback-routes-rs/go
replace rust-anything.local/portapi_models_rs => ./rust/portapi-models-rs/go
replace rust-anything.local/portapi_runtime_hosts_rs => ./rust/portapi-runtime-hosts-rs/go
replace rust-anything.local/portapi_netlimit_rs => ./rust/portapi-netlimit-rs/go
