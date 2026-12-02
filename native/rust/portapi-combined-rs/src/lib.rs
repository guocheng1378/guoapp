//! 合并版 Rust 动态库入口，由 scripts/gen_rust_combined.py 生成，请勿手改。
//!
//! 每个成员包的 no_mangle 导出必须原样出现在本库的导出表里，Go 包装层
//! 才能按原符号名动态链接。#[used] 保活静态把成员包的全部导出钉在最终
//! 产物里，防止链接器裁剪；feature 关闭时对应成员整段不参与编译。

#![allow(dead_code)]

/// 保活载体：只关心指针本身，不关心被引用函数的签名。
struct Keep(*const ());
// 静态量要求 Sync，裸指针不满足，这里只读不碰，手动声明线程安全。
unsafe impl Sync for Keep {}

// portapi-beabox-rs：8 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_beabox_rs")]
#[used]
static KEEP_PORTAPI_BEABOX_RS: [Keep; 8] = [
    Keep(portapi_beabox_rs::rust_anything_call_portapi_beabox_rs as *const ()),
    Keep(portapi_beabox_rs::rust_anything_free_portapi_beabox_rs as *const ()),
    Keep(portapi_beabox_rs::rust_anything_t_portapi_beabox_rs_PortBeaboxDecrypt as *const ()),
    Keep(portapi_beabox_rs::rust_anything_t_portapi_beabox_rs_PortBeaboxDramaFromRow as *const ()),
    Keep(portapi_beabox_rs::rust_anything_t_portapi_beabox_rs_PortBeaboxPlayURL as *const ()),
    Keep(portapi_beabox_rs::rust_anything_t_portapi_beabox_rs_PortBeaboxRows as *const ()),
    Keep(portapi_beabox_rs::rust_anything_t_portapi_beabox_rs_PortBeaboxValidCategory as *const ()),
    Keep(portapi_beabox_rs::rust_anything_t_portapi_beabox_rs_PortBeaboxXorDecode as *const ()),
];


// portapi-build-rs：6 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_build_rs")]
#[used]
static KEEP_PORTAPI_BUILD_RS: [Keep; 6] = [
    Keep(portapi_build_rs::rust_anything_call_portapi_build_rs as *const ()),
    Keep(portapi_build_rs::rust_anything_free_portapi_build_rs as *const ()),
    Keep(portapi_build_rs::rust_anything_w_portapi_build_rs_PortNativeAuthorizeInput as *const ()),
    Keep(portapi_build_rs::rust_anything_w_portapi_build_rs_PortNativeChapterAvailable as *const ()),
    Keep(portapi_build_rs::rust_anything_w_portapi_build_rs_PortNativeDramaAvailable as *const ()),
    Keep(portapi_build_rs::rust_anything_w_portapi_build_rs_PortNativeSourceAvailable as *const ()),
];


// portapi-catalog-key-rs：10 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_catalog_key_rs")]
#[used]
static KEEP_PORTAPI_CATALOG_KEY_RS: [Keep; 10] = [
    Keep(portapi_catalog_key_rs::rust_anything_call_portapi_catalog_key_rs as *const ()),
    Keep(portapi_catalog_key_rs::rust_anything_free_portapi_catalog_key_rs as *const ()),
    Keep(portapi_catalog_key_rs::rust_anything_t_portapi_catalog_key_rs_PortNativeCatalogKey as *const ()),
    Keep(portapi_catalog_key_rs::rust_anything_t_portapi_catalog_key_rs_PortNormalizeNativeSort as *const ()),
    Keep(portapi_catalog_key_rs::rust_anything_t_portapi_catalog_key_rs_PortValidBeaboxCategory as *const ()),
    Keep(portapi_catalog_key_rs::rust_anything_t_portapi_catalog_key_rs_PortValidHeitaoCategory as *const ()),
    Keep(portapi_catalog_key_rs::rust_anything_t_portapi_catalog_key_rs_PortValidHuangjuID as *const ()),
    Keep(portapi_catalog_key_rs::rust_anything_t_portapi_catalog_key_rs_PortValidJinguoDuanjuCategory as *const ()),
    Keep(portapi_catalog_key_rs::rust_anything_t_portapi_catalog_key_rs_PortValidNativeCategory as *const ()),
    Keep(portapi_catalog_key_rs::rust_anything_t_portapi_catalog_key_rs_PortValidYeguoCategory as *const ()),
];


// portapi-catalog-merge-rs：7 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_catalog_merge_rs")]
#[used]
static KEEP_PORTAPI_CATALOG_MERGE_RS: [Keep; 7] = [
    Keep(portapi_catalog_merge_rs::rust_anything_call_portapi_catalog_merge_rs as *const ()),
    Keep(portapi_catalog_merge_rs::rust_anything_free_portapi_catalog_merge_rs as *const ()),
    Keep(portapi_catalog_merge_rs::rust_anything_t_portapi_catalog_merge_rs_PortCatalogBaseSource as *const ()),
    Keep(portapi_catalog_merge_rs::rust_anything_t_portapi_catalog_merge_rs_PortMergeNativeCatalog as *const ()),
    Keep(portapi_catalog_merge_rs::rust_anything_t_portapi_catalog_merge_rs_PortMergeNativeDrama as *const ()),
    Keep(portapi_catalog_merge_rs::rust_anything_t_portapi_catalog_merge_rs_PortMigrateNativeDrama as *const ()),
    Keep(portapi_catalog_merge_rs::rust_anything_t_portapi_catalog_merge_rs_PortNativeGenericCategory as *const ()),
];


// portapi-categories-rs：6 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_categories_rs")]
#[used]
static KEEP_PORTAPI_CATEGORIES_RS: [Keep; 6] = [
    Keep(portapi_categories_rs::rust_anything_call_portapi_categories_rs as *const ()),
    Keep(portapi_categories_rs::rust_anything_free_portapi_categories_rs as *const ()),
    Keep(portapi_categories_rs::rust_anything_w_portapi_categories_rs_PortFilterDuanjuCategories as *const ()),
    Keep(portapi_categories_rs::rust_anything_w_portapi_categories_rs_PortNativeCatalogKey as *const ()),
    Keep(portapi_categories_rs::rust_anything_w_portapi_categories_rs_PortNormalizeNativeSort as *const ()),
    Keep(portapi_categories_rs::rust_anything_w_portapi_categories_rs_PortValidNativeCategory as *const ()),
];


// portapi-cenc-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_cenc_rs")]
#[used]
static KEEP_PORTAPI_CENC_RS: [Keep; 4] = [
    Keep(portapi_cenc_rs::rust_anything_call_portapi_cenc_rs as *const ()),
    Keep(portapi_cenc_rs::rust_anything_free_portapi_cenc_rs as *const ()),
    Keep(portapi_cenc_rs::rust_anything_t_portapi_cenc_rs_PortCencApply as *const ()),
    Keep(portapi_cenc_rs::rust_anything_t_portapi_cenc_rs_PortCencLayout as *const ()),
];


// portapi-cluster-a-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_cluster_a_rs")]
#[used]
static KEEP_PORTAPI_CLUSTER_A_RS: [Keep; 4] = [
    Keep(portapi_cluster_a_rs::rust_anything_call_portapi_cluster_a_rs as *const ()),
    Keep(portapi_cluster_a_rs::rust_anything_free_portapi_cluster_a_rs as *const ()),
    Keep(portapi_cluster_a_rs::rust_anything_t_portapi_cluster_a_rs_PortDongpiandiHomeExpiryUnix as *const ()),
    Keep(portapi_cluster_a_rs::rust_anything_t_portapi_cluster_a_rs_PortNativeNeedsExtraMetadata as *const ()),
];


// portapi-cluster-b-rs：3 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_cluster_b_rs")]
#[used]
static KEEP_PORTAPI_CLUSTER_B_RS: [Keep; 3] = [
    Keep(portapi_cluster_b_rs::rust_anything_call_portapi_cluster_b_rs as *const ()),
    Keep(portapi_cluster_b_rs::rust_anything_free_portapi_cluster_b_rs as *const ()),
    Keep(portapi_cluster_b_rs::rust_anything_w_portapi_cluster_b_rs_PortNativeContentRange as *const ()),
];


// portapi-config-source-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_config_source_rs")]
#[used]
static KEEP_PORTAPI_CONFIG_SOURCE_RS: [Keep; 4] = [
    Keep(portapi_config_source_rs::rust_anything_call_portapi_config_source_rs as *const ()),
    Keep(portapi_config_source_rs::rust_anything_free_portapi_config_source_rs as *const ()),
    Keep(portapi_config_source_rs::rust_anything_w_portapi_config_source_rs_PortDongpiandiHomeExpiryUnix as *const ()),
    Keep(portapi_config_source_rs::rust_anything_w_portapi_config_source_rs_PortSetAppConfigSourceURL as *const ()),
];


// portapi-core-misc-rs：9 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_core_misc_rs")]
#[used]
static KEEP_PORTAPI_CORE_MISC_RS: [Keep; 9] = [
    Keep(portapi_core_misc_rs::rust_anything_call_portapi_core_misc_rs as *const ()),
    Keep(portapi_core_misc_rs::rust_anything_free_portapi_core_misc_rs as *const ()),
    Keep(portapi_core_misc_rs::rust_anything_t_portapi_core_misc_rs_PortAnyList as *const ()),
    Keep(portapi_core_misc_rs::rust_anything_t_portapi_core_misc_rs_PortM3u8Duration as *const ()),
    Keep(portapi_core_misc_rs::rust_anything_t_portapi_core_misc_rs_PortNestedMap as *const ()),
    Keep(portapi_core_misc_rs::rust_anything_t_portapi_core_misc_rs_PortParseRouterData as *const ()),
    Keep(portapi_core_misc_rs::rust_anything_t_portapi_core_misc_rs_PortRecommendationValidate as *const ()),
    Keep(portapi_core_misc_rs::rust_anything_t_portapi_core_misc_rs_PortRouterLoaderMap as *const ()),
    Keep(portapi_core_misc_rs::rust_anything_t_portapi_core_misc_rs_PortWebMediaUserAgent as *const ()),
];


// portapi-cover-rs：7 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_cover_rs")]
#[used]
static KEEP_PORTAPI_COVER_RS: [Keep; 7] = [
    Keep(portapi_cover_rs::rust_anything_call_portapi_cover_rs as *const ()),
    Keep(portapi_cover_rs::rust_anything_free_portapi_cover_rs as *const ()),
    Keep(portapi_cover_rs::rust_anything_w_portapi_cover_rs_PortDecodeBeaboxDataURLCover as *const ()),
    Keep(portapi_cover_rs::rust_anything_w_portapi_cover_rs_PortHongguoCoverAddress as *const ()),
    Keep(portapi_cover_rs::rust_anything_w_portapi_cover_rs_PortNativeDecodeCover as *const ()),
    Keep(portapi_cover_rs::rust_anything_w_portapi_cover_rs_PortNativeIsCoverImage as *const ()),
    Keep(portapi_cover_rs::rust_anything_w_portapi_cover_rs_PortValidNativeCoverURL as *const ()),
];


// portapi-custom-sources-rs：7 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_custom_sources_rs")]
#[used]
static KEEP_PORTAPI_CUSTOM_SOURCES_RS: [Keep; 7] = [
    Keep(portapi_custom_sources_rs::rust_anything_call_portapi_custom_sources_rs as *const ()),
    Keep(portapi_custom_sources_rs::rust_anything_free_portapi_custom_sources_rs as *const ()),
    Keep(portapi_custom_sources_rs::rust_anything_t_portapi_custom_sources_rs_PortApplyCustomSources as *const ()),
    Keep(portapi_custom_sources_rs::rust_anything_t_portapi_custom_sources_rs_PortNormalizeCustomSourceBase as *const ()),
    Keep(portapi_custom_sources_rs::rust_anything_t_portapi_custom_sources_rs_PortParseCustomSourceHeaders as *const ()),
    Keep(portapi_custom_sources_rs::rust_anything_t_portapi_custom_sources_rs_PortParseCustomSourceSpec as *const ()),
    Keep(portapi_custom_sources_rs::rust_anything_t_portapi_custom_sources_rs_PortSanitizeCustomSourceName as *const ()),
];


// portapi-danmaku-page-rs：5 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_danmaku_page_rs")]
#[used]
static KEEP_PORTAPI_DANMAKU_PAGE_RS: [Keep; 5] = [
    Keep(portapi_danmaku_page_rs::rust_anything_call_portapi_danmaku_page_rs as *const ()),
    Keep(portapi_danmaku_page_rs::rust_anything_free_portapi_danmaku_page_rs as *const ()),
    Keep(portapi_danmaku_page_rs::rust_anything_t_portapi_danmaku_page_rs_PortDanmakuPlaybackIDs as *const ()),
    Keep(portapi_danmaku_page_rs::rust_anything_t_portapi_danmaku_page_rs_PortDongpiandiPlaybackIDs as *const ()),
    Keep(portapi_danmaku_page_rs::rust_anything_t_portapi_danmaku_page_rs_PortParseHongguoDanmaku as *const ()),
];


// portapi-danmaku-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_danmaku_rs")]
#[used]
static KEEP_PORTAPI_DANMAKU_RS: [Keep; 4] = [
    Keep(portapi_danmaku_rs::rust_anything_call_portapi_danmaku_rs as *const ()),
    Keep(portapi_danmaku_rs::rust_anything_free_portapi_danmaku_rs as *const ()),
    Keep(portapi_danmaku_rs::rust_anything_t_portapi_danmaku_rs_PortExpandDanmakuEmoji as *const ()),
    Keep(portapi_danmaku_rs::rust_anything_t_portapi_danmaku_rs_PortTrimDanmakuText as *const ()),
];


// portapi-dongpiandi-rs：27 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_dongpiandi_rs")]
#[used]
static KEEP_PORTAPI_DONGPIANDI_RS: [Keep; 27] = [
    Keep(portapi_dongpiandi_rs::rust_anything_call_portapi_dongpiandi_rs as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_free_portapi_dongpiandi_rs as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiBatchTotal as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiCalendarDays as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiCalendarEpisode as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiCardEpisodes as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiContentKind as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiDirectMediaLine as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiDisplayEpisodes as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiDramaFromCalendarItem as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiDramaFromCard as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiEpisodeIsExtra as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiEpisodeNumber as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiExtraEpisodeCount as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiHeat as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiKeepOfficialOnly as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiKindLabel as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiLineMedia as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiLineQuality as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiLineScore as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiPickM3U8 as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiReleaseStatus as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiScore as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiSkipPresetValid as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiSpeedKey as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiTrimExtras as *const ()),
    Keep(portapi_dongpiandi_rs::rust_anything_t_portapi_dongpiandi_rs_PortDongpiandiWeekdayLabel as *const ()),
];


// portapi-download-hls-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_download_hls_rs")]
#[used]
static KEEP_PORTAPI_DOWNLOAD_HLS_RS: [Keep; 4] = [
    Keep(portapi_download_hls_rs::rust_anything_call_portapi_download_hls_rs as *const ()),
    Keep(portapi_download_hls_rs::rust_anything_free_portapi_download_hls_rs as *const ()),
    Keep(portapi_download_hls_rs::rust_anything_t_portapi_download_hls_rs_PortNativeDownloadAssetName as *const ()),
    Keep(portapi_download_hls_rs::rust_anything_t_portapi_download_hls_rs_PortNativeHLSAttributes as *const ()),
];


// portapi-downloads-rs：6 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_downloads_rs")]
#[used]
static KEEP_PORTAPI_DOWNLOADS_RS: [Keep; 6] = [
    Keep(portapi_downloads_rs::rust_anything_call_portapi_downloads_rs as *const ()),
    Keep(portapi_downloads_rs::rust_anything_free_portapi_downloads_rs as *const ()),
    Keep(portapi_downloads_rs::rust_anything_w_portapi_downloads_rs_PortNativeDownloadError as *const ()),
    Keep(portapi_downloads_rs::rust_anything_w_portapi_downloads_rs_PortNativeDownloadFolderSafe as *const ()),
    Keep(portapi_downloads_rs::rust_anything_w_portapi_downloads_rs_PortNativeDownloadID as *const ()),
    Keep(portapi_downloads_rs::rust_anything_w_portapi_downloads_rs_PortNativeDownloadVersion as *const ()),
];


// portapi-drpy-parse-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_drpy_parse_rs")]
#[used]
static KEEP_PORTAPI_DRPY_PARSE_RS: [Keep; 4] = [
    Keep(portapi_drpy_parse_rs::rust_anything_call_portapi_drpy_parse_rs as *const ()),
    Keep(portapi_drpy_parse_rs::rust_anything_free_portapi_drpy_parse_rs as *const ()),
    Keep(portapi_drpy_parse_rs::rust_anything_t_portapi_drpy_parse_rs_PortDrpyPDFA as *const ()),
    Keep(portapi_drpy_parse_rs::rust_anything_t_portapi_drpy_parse_rs_PortDrpyPDFH as *const ()),
];


// portapi-drpy-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_drpy_rs")]
#[used]
static KEEP_PORTAPI_DRPY_RS: [Keep; 4] = [
    Keep(portapi_drpy_rs::rust_anything_call_portapi_drpy_rs as *const ()),
    Keep(portapi_drpy_rs::rust_anything_free_portapi_drpy_rs as *const ()),
    Keep(portapi_drpy_rs::rust_anything_t_portapi_drpy_rs_PortDrpyAESCBC as *const ()),
    Keep(portapi_drpy_rs::rust_anything_t_portapi_drpy_rs_PortDrpyAESECB as *const ()),
];


// portapi-drpy-rule-rs：11 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_drpy_rule_rs")]
#[used]
static KEEP_PORTAPI_DRPY_RULE_RS: [Keep; 11] = [
    Keep(portapi_drpy_rule_rs::rust_anything_call_portapi_drpy_rule_rs as *const ()),
    Keep(portapi_drpy_rule_rs::rust_anything_free_portapi_drpy_rule_rs as *const ()),
    Keep(portapi_drpy_rule_rs::rust_anything_t_portapi_drpy_rule_rs_PortDrpyBuildPageURL as *const ()),
    Keep(portapi_drpy_rule_rs::rust_anything_t_portapi_drpy_rule_rs_PortDrpyCleanText as *const ()),
    Keep(portapi_drpy_rule_rs::rust_anything_t_portapi_drpy_rule_rs_PortDrpyExpandPage as *const ()),
    Keep(portapi_drpy_rule_rs::rust_anything_t_portapi_drpy_rule_rs_PortDrpyIsDirectMedia as *const ()),
    Keep(portapi_drpy_rule_rs::rust_anything_t_portapi_drpy_rule_rs_PortDrpyIsRuleStyleScript as *const ()),
    Keep(portapi_drpy_rule_rs::rust_anything_t_portapi_drpy_rule_rs_PortDrpyRegexGroup as *const ()),
    Keep(portapi_drpy_rule_rs::rust_anything_t_portapi_drpy_rule_rs_PortDrpyRuleVodsToDramas as *const ()),
    Keep(portapi_drpy_rule_rs::rust_anything_t_portapi_drpy_rule_rs_PortDrpySniffMedia as *const ()),
    Keep(portapi_drpy_rule_rs::rust_anything_t_portapi_drpy_rule_rs_PortDrpySplitDetailID as *const ()),
];


// portapi-drpy-source-rs：7 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_drpy_source_rs")]
#[used]
static KEEP_PORTAPI_DRPY_SOURCE_RS: [Keep; 7] = [
    Keep(portapi_drpy_source_rs::rust_anything_call_portapi_drpy_source_rs as *const ()),
    Keep(portapi_drpy_source_rs::rust_anything_free_portapi_drpy_source_rs as *const ()),
    Keep(portapi_drpy_source_rs::rust_anything_t_portapi_drpy_source_rs_PortDrpySourceChapters as *const ()),
    Keep(portapi_drpy_source_rs::rust_anything_t_portapi_drpy_source_rs_PortDrpySourceGunzipScript as *const ()),
    Keep(portapi_drpy_source_rs::rust_anything_t_portapi_drpy_source_rs_PortDrpySourceIsFuncStyleScript as *const ()),
    Keep(portapi_drpy_source_rs::rust_anything_t_portapi_drpy_source_rs_PortDrpySourceNormalizeScript as *const ()),
    Keep(portapi_drpy_source_rs::rust_anything_t_portapi_drpy_source_rs_PortDrpySourceVodsToDramas as *const ()),
];


// portapi-duanju-rs：12 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_duanju_rs")]
#[used]
static KEEP_PORTAPI_DUANJU_RS: [Keep; 12] = [
    Keep(portapi_duanju_rs::rust_anything_call_portapi_duanju_rs as *const ()),
    Keep(portapi_duanju_rs::rust_anything_free_portapi_duanju_rs as *const ()),
    Keep(portapi_duanju_rs::rust_anything_t_portapi_duanju_rs_PortDuanjuFirstCategory as *const ()),
    Keep(portapi_duanju_rs::rust_anything_t_portapi_duanju_rs_PortDuanjuQueryEscape as *const ()),
    Keep(portapi_duanju_rs::rust_anything_t_portapi_duanju_rs_PortDuanjuSourceForHost as *const ()),
    Keep(portapi_duanju_rs::rust_anything_t_portapi_duanju_rs_PortDuanjuSourceSpecFor as *const ()),
    Keep(portapi_duanju_rs::rust_anything_t_portapi_duanju_rs_PortDuanjuStaticCategories as *const ()),
    Keep(portapi_duanju_rs::rust_anything_t_portapi_duanju_rs_PortDuanjuSupportsPaging as *const ()),
    Keep(portapi_duanju_rs::rust_anything_t_portapi_duanju_rs_PortDuanjuSupportsSearch as *const ()),
    Keep(portapi_duanju_rs::rust_anything_t_portapi_duanju_rs_PortIsDuanjuProviderSource as *const ()),
    Keep(portapi_duanju_rs::rust_anything_t_portapi_duanju_rs_PortProviderMediaFromResolved as *const ()),
    Keep(portapi_duanju_rs::rust_anything_t_portapi_duanju_rs_PortValidDuanjuCategory as *const ()),
];


// portapi-hanxiaoquan-rs：11 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_hanxiaoquan_rs")]
#[used]
static KEEP_PORTAPI_HANXIAOQUAN_RS: [Keep; 11] = [
    Keep(portapi_hanxiaoquan_rs::rust_anything_call_portapi_hanxiaoquan_rs as *const ()),
    Keep(portapi_hanxiaoquan_rs::rust_anything_free_portapi_hanxiaoquan_rs as *const ()),
    Keep(portapi_hanxiaoquan_rs::rust_anything_t_portapi_hanxiaoquan_rs_PortHanxiaoquanClean as *const ()),
    Keep(portapi_hanxiaoquan_rs::rust_anything_t_portapi_hanxiaoquan_rs_PortHanxiaoquanFixURL as *const ()),
    Keep(portapi_hanxiaoquan_rs::rust_anything_t_portapi_hanxiaoquan_rs_PortHanxiaoquanInfoFields as *const ()),
    Keep(portapi_hanxiaoquan_rs::rust_anything_t_portapi_hanxiaoquan_rs_PortHanxiaoquanNumericID as *const ()),
    Keep(portapi_hanxiaoquan_rs::rust_anything_t_portapi_hanxiaoquan_rs_PortHanxiaoquanPageCount as *const ()),
    Keep(portapi_hanxiaoquan_rs::rust_anything_t_portapi_hanxiaoquan_rs_PortHanxiaoquanParseCards as *const ()),
    Keep(portapi_hanxiaoquan_rs::rust_anything_t_portapi_hanxiaoquan_rs_PortHanxiaoquanPickPlaylist as *const ()),
    Keep(portapi_hanxiaoquan_rs::rust_anything_t_portapi_hanxiaoquan_rs_PortHanxiaoquanPlayURL as *const ()),
    Keep(portapi_hanxiaoquan_rs::rust_anything_t_portapi_hanxiaoquan_rs_PortHanxiaoquanValidCategory as *const ()),
];


// portapi-heif-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_heif_rs")]
#[used]
static KEEP_PORTAPI_HEIF_RS: [Keep; 4] = [
    Keep(portapi_heif_rs::rust_anything_call_portapi_heif_rs as *const ()),
    Keep(portapi_heif_rs::rust_anything_free_portapi_heif_rs as *const ()),
    Keep(portapi_heif_rs::rust_anything_t_portapi_heif_rs_PortHeicExtract as *const ()),
    Keep(portapi_heif_rs::rust_anything_t_portapi_heif_rs_PortHeicIsImage as *const ()),
];


// portapi-heitao-rs：16 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_heitao_rs")]
#[used]
static KEEP_PORTAPI_HEITAO_RS: [Keep; 16] = [
    Keep(portapi_heitao_rs::rust_anything_call_portapi_heitao_rs as *const ()),
    Keep(portapi_heitao_rs::rust_anything_free_portapi_heitao_rs as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoCatalogAddress as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoCategoryName as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoChapters as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoDecryptMediaURL as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoEpisodeCount as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoPageCount as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoParseCards as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoPlayerID as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoReadPlayerConfig as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoRouteParameters as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoSeparateEpisode as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoSeriesMetadata as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoTags as *const ()),
    Keep(portapi_heitao_rs::rust_anything_t_portapi_heitao_rs_PortHeitaoValidCategory as *const ()),
];


// portapi-helpers-rs：24 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_helpers_rs")]
#[used]
static KEEP_PORTAPI_HELPERS_RS: [Keep; 24] = [
    Keep(portapi_helpers_rs::rust_anything_call_portapi_helpers_rs as *const ()),
    Keep(portapi_helpers_rs::rust_anything_free_portapi_helpers_rs as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortChapterID as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortCoverAddress as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortDramaID as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortHTTPMediaURL as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortIsNumericID as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortLooksLikeMedia as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortMD5 as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortMapList as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortNativeText as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortParseNumber as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortPlainText as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortRedactErrorString as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortReleaseStatus as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortTruncate as *const ()),
    Keep(portapi_helpers_rs::rust_anything_t_portapi_helpers_rs_PortViewsText as *const ()),
    Keep(portapi_helpers_rs::rust_anything_w_portapi_helpers_rs_PortCover as *const ()),
    Keep(portapi_helpers_rs::rust_anything_w_portapi_helpers_rs_PortFindBool as *const ()),
    Keep(portapi_helpers_rs::rust_anything_w_portapi_helpers_rs_PortFindInt as *const ()),
    Keep(portapi_helpers_rs::rust_anything_w_portapi_helpers_rs_PortFindList as *const ()),
    Keep(portapi_helpers_rs::rust_anything_w_portapi_helpers_rs_PortFindMap as *const ()),
    Keep(portapi_helpers_rs::rust_anything_w_portapi_helpers_rs_PortFindString as *const ()),
    Keep(portapi_helpers_rs::rust_anything_w_portapi_helpers_rs_PortFirstNonEmpty as *const ()),
];


// portapi-hongguo-rs：10 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_hongguo_rs")]
#[used]
static KEEP_PORTAPI_HONGGUO_RS: [Keep; 10] = [
    Keep(portapi_hongguo_rs::rust_anything_call_portapi_hongguo_rs as *const ()),
    Keep(portapi_hongguo_rs::rust_anything_free_portapi_hongguo_rs as *const ()),
    Keep(portapi_hongguo_rs::rust_anything_t_portapi_hongguo_rs_PortAnyList as *const ()),
    Keep(portapi_hongguo_rs::rust_anything_t_portapi_hongguo_rs_PortHongguoDramaFromAny as *const ()),
    Keep(portapi_hongguo_rs::rust_anything_t_portapi_hongguo_rs_PortHongguoPublicVideoPath as *const ()),
    Keep(portapi_hongguo_rs::rust_anything_t_portapi_hongguo_rs_PortHongguoSEOAvailable as *const ()),
    Keep(portapi_hongguo_rs::rust_anything_t_portapi_hongguo_rs_PortHongguoWebMediaUserAgent as *const ()),
    Keep(portapi_hongguo_rs::rust_anything_t_portapi_hongguo_rs_PortNestedMap as *const ()),
    Keep(portapi_hongguo_rs::rust_anything_t_portapi_hongguo_rs_PortParseHongguoProtectedPlayInfo as *const ()),
    Keep(portapi_hongguo_rs::rust_anything_t_portapi_hongguo_rs_PortRouterLoaderMap as *const ()),
];


// portapi-hongguo-search-seasons-rs：6 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_hongguo_search_seasons_rs")]
#[used]
static KEEP_PORTAPI_HONGGUO_SEARCH_SEASONS_RS: [Keep; 6] = [
    Keep(portapi_hongguo_search_seasons_rs::rust_anything_call_portapi_hongguo_search_seasons_rs as *const ()),
    Keep(portapi_hongguo_search_seasons_rs::rust_anything_free_portapi_hongguo_search_seasons_rs as *const ()),
    Keep(portapi_hongguo_search_seasons_rs::rust_anything_t_portapi_hongguo_search_seasons_rs_PortHongguoSearchChineseSeason as *const ()),
    Keep(portapi_hongguo_search_seasons_rs::rust_anything_t_portapi_hongguo_search_seasons_rs_PortHongguoSearchSeriesGroups as *const ()),
    Keep(portapi_hongguo_search_seasons_rs::rust_anything_t_portapi_hongguo_search_seasons_rs_PortHongguoSearchSeriesNextQuery as *const ()),
    Keep(portapi_hongguo_search_seasons_rs::rust_anything_w_portapi_hongguo_search_seasons_rs_PortHongguoSearchSeason as *const ()),
];


// portapi-hongguo-sign-rs：9 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_hongguo_sign_rs")]
#[used]
static KEEP_PORTAPI_HONGGUO_SIGN_RS: [Keep; 9] = [
    Keep(portapi_hongguo_sign_rs::rust_anything_call_portapi_hongguo_sign_rs as *const ()),
    Keep(portapi_hongguo_sign_rs::rust_anything_free_portapi_hongguo_sign_rs as *const ()),
    Keep(portapi_hongguo_sign_rs::rust_anything_t_portapi_hongguo_sign_rs_PortHongguoCommentArgus as *const ()),
    Keep(portapi_hongguo_sign_rs::rust_anything_t_portapi_hongguo_sign_rs_PortHongguoCommentGorgon as *const ()),
    Keep(portapi_hongguo_sign_rs::rust_anything_t_portapi_hongguo_sign_rs_PortHongguoCommentLadon as *const ()),
    Keep(portapi_hongguo_sign_rs::rust_anything_t_portapi_hongguo_sign_rs_PortHongguoGorgon as *const ()),
    Keep(portapi_hongguo_sign_rs::rust_anything_t_portapi_hongguo_sign_rs_PortHongguoPlayerArgus as *const ()),
    Keep(portapi_hongguo_sign_rs::rust_anything_t_portapi_hongguo_sign_rs_PortHongguoPlayerLadon as *const ()),
    Keep(portapi_hongguo_sign_rs::rust_anything_t_portapi_hongguo_sign_rs_PortHongguoSM3 as *const ()),
];


// portapi-hongguo-v5-sign-rs：10 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_hongguo_v5_sign_rs")]
#[used]
static KEEP_PORTAPI_HONGGUO_V5_SIGN_RS: [Keep; 10] = [
    Keep(portapi_hongguo_v5_sign_rs::rust_anything_call_portapi_hongguo_v5_sign_rs as *const ()),
    Keep(portapi_hongguo_v5_sign_rs::rust_anything_free_portapi_hongguo_v5_sign_rs as *const ()),
    Keep(portapi_hongguo_v5_sign_rs::rust_anything_t_portapi_hongguo_v5_sign_rs_PortHongguoV5Carrier as *const ()),
    Keep(portapi_hongguo_v5_sign_rs::rust_anything_t_portapi_hongguo_v5_sign_rs_PortHongguoV5Hash as *const ()),
    Keep(portapi_hongguo_v5_sign_rs::rust_anything_t_portapi_hongguo_v5_sign_rs_PortHongguoV5Helios as *const ()),
    Keep(portapi_hongguo_v5_sign_rs::rust_anything_t_portapi_hongguo_v5_sign_rs_PortHongguoV5Iv as *const ()),
    Keep(portapi_hongguo_v5_sign_rs::rust_anything_t_portapi_hongguo_v5_sign_rs_PortHongguoV5Medusa as *const ()),
    Keep(portapi_hongguo_v5_sign_rs::rust_anything_t_portapi_hongguo_v5_sign_rs_PortHongguoV5Proto as *const ()),
    Keep(portapi_hongguo_v5_sign_rs::rust_anything_t_portapi_hongguo_v5_sign_rs_PortHongguoV5Sign as *const ()),
    Keep(portapi_hongguo_v5_sign_rs::rust_anything_t_portapi_hongguo_v5_sign_rs_PortHongguoV5Xmxor as *const ()),
];


// portapi-html-entity-rs：8 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_html_entity_rs")]
#[used]
static KEEP_PORTAPI_HTML_ENTITY_RS: [Keep; 8] = [
    Keep(portapi_html_entity_rs::rust_anything_call_portapi_html_entity_rs as *const ()),
    Keep(portapi_html_entity_rs::rust_anything_free_portapi_html_entity_rs as *const ()),
    Keep(portapi_html_entity_rs::rust_anything_t_portapi_html_entity_rs_PortHtmlEscapeCommentString as *const ()),
    Keep(portapi_html_entity_rs::rust_anything_t_portapi_html_entity_rs_PortHtmlEscapeString as *const ()),
    Keep(portapi_html_entity_rs::rust_anything_t_portapi_html_entity_rs_PortHtmlLower as *const ()),
    Keep(portapi_html_entity_rs::rust_anything_t_portapi_html_entity_rs_PortHtmlUnescape as *const ()),
    Keep(portapi_html_entity_rs::rust_anything_t_portapi_html_entity_rs_PortHtmlUnescapeEntity as *const ()),
    Keep(portapi_html_entity_rs::rust_anything_t_portapi_html_entity_rs_PortHtmlUnescapeString as *const ()),
];


// portapi-html-parser-rs：6 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_html_parser_rs")]
#[used]
static KEEP_PORTAPI_HTML_PARSER_RS: [Keep; 6] = [
    Keep(portapi_html_parser_rs::rust_anything_call_portapi_html_parser_rs as *const ()),
    Keep(portapi_html_parser_rs::rust_anything_free_portapi_html_parser_rs as *const ()),
    Keep(portapi_html_parser_rs::rust_anything_t_portapi_html_parser_rs_PortHtmlIterate as *const ()),
    Keep(portapi_html_parser_rs::rust_anything_t_portapi_html_parser_rs_PortHtmlParseFragmentRender as *const ()),
    Keep(portapi_html_parser_rs::rust_anything_t_portapi_html_parser_rs_PortHtmlParseRender as *const ()),
    Keep(portapi_html_parser_rs::rust_anything_t_portapi_html_parser_rs_PortHtmlParseTree as *const ()),
];


// portapi-html-tokenizer-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_html_tokenizer_rs")]
#[used]
static KEEP_PORTAPI_HTML_TOKENIZER_RS: [Keep; 4] = [
    Keep(portapi_html_tokenizer_rs::rust_anything_call_portapi_html_tokenizer_rs as *const ()),
    Keep(portapi_html_tokenizer_rs::rust_anything_free_portapi_html_tokenizer_rs as *const ()),
    Keep(portapi_html_tokenizer_rs::rust_anything_t_portapi_html_tokenizer_rs_PortHtmlParseDoctype as *const ()),
    Keep(portapi_html_tokenizer_rs::rust_anything_t_portapi_html_tokenizer_rs_PortHtmlTokenizeAll as *const ()),
];


// portapi-huangdou-rs：12 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_huangdou_rs")]
#[used]
static KEEP_PORTAPI_HUANGDOU_RS: [Keep; 12] = [
    Keep(portapi_huangdou_rs::rust_anything_call_portapi_huangdou_rs as *const ()),
    Keep(portapi_huangdou_rs::rust_anything_free_portapi_huangdou_rs as *const ()),
    Keep(portapi_huangdou_rs::rust_anything_t_portapi_huangdou_rs_PortHuangdouAESCBC as *const ()),
    Keep(portapi_huangdou_rs::rust_anything_t_portapi_huangdou_rs_PortHuangdouAtoiDefault as *const ()),
    Keep(portapi_huangdou_rs::rust_anything_t_portapi_huangdou_rs_PortHuangdouDataMap as *const ()),
    Keep(portapi_huangdou_rs::rust_anything_t_portapi_huangdou_rs_PortHuangdouDecode as *const ()),
    Keep(portapi_huangdou_rs::rust_anything_t_portapi_huangdou_rs_PortHuangdouHostName as *const ()),
    Keep(portapi_huangdou_rs::rust_anything_t_portapi_huangdou_rs_PortHuangdouKeyWith as *const ()),
    Keep(portapi_huangdou_rs::rust_anything_t_portapi_huangdou_rs_PortHuangdouList as *const ()),
    Keep(portapi_huangdou_rs::rust_anything_t_portapi_huangdou_rs_PortHuangdouPreviewOnly as *const ()),
    Keep(portapi_huangdou_rs::rust_anything_t_portapi_huangdou_rs_PortHuangdouProbeCandidates as *const ()),
    Keep(portapi_huangdou_rs::rust_anything_t_portapi_huangdou_rs_PortHuangdouQuickHosts as *const ()),
];


// portapi-huangju-rs：8 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_huangju_rs")]
#[used]
static KEEP_PORTAPI_HUANGJU_RS: [Keep; 8] = [
    Keep(portapi_huangju_rs::rust_anything_call_portapi_huangju_rs as *const ()),
    Keep(portapi_huangju_rs::rust_anything_free_portapi_huangju_rs as *const ()),
    Keep(portapi_huangju_rs::rust_anything_t_portapi_huangju_rs_PortHuangjuCategoryNames as *const ()),
    Keep(portapi_huangju_rs::rust_anything_t_portapi_huangju_rs_PortHuangjuDramaFromMap as *const ()),
    Keep(portapi_huangju_rs::rust_anything_t_portapi_huangju_rs_PortHuangjuExpiration as *const ()),
    Keep(portapi_huangju_rs::rust_anything_t_portapi_huangju_rs_PortHuangjuInteger as *const ()),
    Keep(portapi_huangju_rs::rust_anything_t_portapi_huangju_rs_PortHuangjuMediaCredentials as *const ()),
    Keep(portapi_huangju_rs::rust_anything_t_portapi_huangju_rs_PortHuangjuValidID as *const ()),
];


// portapi-jinguoduanju-rs：5 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_jinguoduanju_rs")]
#[used]
static KEEP_PORTAPI_JINGUODUANJU_RS: [Keep; 5] = [
    Keep(portapi_jinguoduanju_rs::rust_anything_call_portapi_jinguoduanju_rs as *const ()),
    Keep(portapi_jinguoduanju_rs::rust_anything_free_portapi_jinguoduanju_rs as *const ()),
    Keep(portapi_jinguoduanju_rs::rust_anything_t_portapi_jinguoduanju_rs_PortJinguoDuanjuContentSite as *const ()),
    Keep(portapi_jinguoduanju_rs::rust_anything_t_portapi_jinguoduanju_rs_PortJinguoDuanjuErrorMessage as *const ()),
    Keep(portapi_jinguoduanju_rs::rust_anything_t_portapi_jinguoduanju_rs_PortJinguoDuanjuOrigin as *const ()),
];


// portapi-jsmanifest-rs：11 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_jsmanifest_rs")]
#[used]
static KEEP_PORTAPI_JSMANIFEST_RS: [Keep; 11] = [
    Keep(portapi_jsmanifest_rs::rust_anything_call_portapi_jsmanifest_rs as *const ()),
    Keep(portapi_jsmanifest_rs::rust_anything_free_portapi_jsmanifest_rs as *const ()),
    Keep(portapi_jsmanifest_rs::rust_anything_t_portapi_jsmanifest_rs_PortJsModuleHostClaimed as *const ()),
    Keep(portapi_jsmanifest_rs::rust_anything_t_portapi_jsmanifest_rs_PortJsModuleLaneOf as *const ()),
    Keep(portapi_jsmanifest_rs::rust_anything_t_portapi_jsmanifest_rs_PortJsModulePrepend as *const ()),
    Keep(portapi_jsmanifest_rs::rust_anything_t_portapi_jsmanifest_rs_PortJsModuleSourceOverride as *const ()),
    Keep(portapi_jsmanifest_rs::rust_anything_t_portapi_jsmanifest_rs_PortModuleInfoOf as *const ()),
    Keep(portapi_jsmanifest_rs::rust_anything_t_portapi_jsmanifest_rs_PortParseJSModule as *const ()),
    Keep(portapi_jsmanifest_rs::rust_anything_t_portapi_jsmanifest_rs_PortParseModuleAddress as *const ()),
    Keep(portapi_jsmanifest_rs::rust_anything_t_portapi_jsmanifest_rs_PortParseModuleIndex as *const ()),
    Keep(portapi_jsmanifest_rs::rust_anything_t_portapi_jsmanifest_rs_PortPreserveIntegers as *const ()),
];


// portapi-jsmodule-rs：23 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_jsmodule_rs")]
#[used]
static KEEP_PORTAPI_JSMODULE_RS: [Keep; 23] = [
    Keep(portapi_jsmodule_rs::rust_anything_call_portapi_jsmodule_rs as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_free_portapi_jsmodule_rs as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_t_portapi_jsmodule_rs_PortJsChapterId as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_t_portapi_jsmodule_rs_PortJsDramaId as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_t_portapi_jsmodule_rs_PortJsHostEval as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_t_portapi_jsmodule_rs_PortJsMediaMap as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_t_portapi_jsmodule_rs_PortJsModuleCall as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_t_portapi_jsmodule_rs_PortJsModuleFree as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_t_portapi_jsmodule_rs_PortJsModuleHasExport as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_t_portapi_jsmodule_rs_PortJsModuleNew as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_t_portapi_jsmodule_rs_PortJsParseHtml as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_t_portapi_jsmodule_rs_PortJsParseUrl as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_t_portapi_jsmodule_rs_PortJsResolveUrl as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_w_portapi_jsmodule_rs_PortJsAesGcmOpen as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_w_portapi_jsmodule_rs_PortJsAesGcmSeal as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_w_portapi_jsmodule_rs_PortJsEcdhP256 as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_w_portapi_jsmodule_rs_PortJsGzipDecompress as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_w_portapi_jsmodule_rs_PortJsGzipRoundtrip as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_w_portapi_jsmodule_rs_PortJsHkdf as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_w_portapi_jsmodule_rs_PortJsHmacSha256 as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_w_portapi_jsmodule_rs_PortJsMd5 as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_w_portapi_jsmodule_rs_PortJsSha256 as *const ()),
    Keep(portapi_jsmodule_rs::rust_anything_w_portapi_jsmodule_rs_PortJsSha512 as *const ()),
];


// portapi-lan-rs：7 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_lan_rs")]
#[used]
static KEEP_PORTAPI_LAN_RS: [Keep; 7] = [
    Keep(portapi_lan_rs::rust_anything_call_portapi_lan_rs as *const ()),
    Keep(portapi_lan_rs::rust_anything_free_portapi_lan_rs as *const ()),
    Keep(portapi_lan_rs::rust_anything_w_portapi_lan_rs_PortLANAddress as *const ()),
    Keep(portapi_lan_rs::rust_anything_w_portapi_lan_rs_PortLANFingerprint as *const ()),
    Keep(portapi_lan_rs::rust_anything_w_portapi_lan_rs_PortLANPrivate as *const ()),
    Keep(portapi_lan_rs::rust_anything_w_portapi_lan_rs_PortLANShareableAddress as *const ()),
    Keep(portapi_lan_rs::rust_anything_w_portapi_lan_rs_PortLANValidateConfig as *const ()),
];


// portapi-legacy-rs：10 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_legacy_rs")]
#[used]
static KEEP_PORTAPI_LEGACY_RS: [Keep; 10] = [
    Keep(portapi_legacy_rs::rust_anything_call_portapi_legacy_rs as *const ()),
    Keep(portapi_legacy_rs::rust_anything_free_portapi_legacy_rs as *const ()),
    Keep(portapi_legacy_rs::rust_anything_t_portapi_legacy_rs_PortLegacyAPIHashEnabled as *const ()),
    Keep(portapi_legacy_rs::rust_anything_t_portapi_legacy_rs_PortLegacyDecryptResponse as *const ()),
    Keep(portapi_legacy_rs::rust_anything_t_portapi_legacy_rs_PortLegacyDetailUnmarshal as *const ()),
    Keep(portapi_legacy_rs::rust_anything_t_portapi_legacy_rs_PortLegacyEncryptParam as *const ()),
    Keep(portapi_legacy_rs::rust_anything_t_portapi_legacy_rs_PortLegacyPkcs7Pad as *const ()),
    Keep(portapi_legacy_rs::rust_anything_t_portapi_legacy_rs_PortLegacyPkcs7Unpad as *const ()),
    Keep(portapi_legacy_rs::rust_anything_t_portapi_legacy_rs_PortLegacySHA256 as *const ()),
    Keep(portapi_legacy_rs::rust_anything_t_portapi_legacy_rs_PortLegacyTabListUnmarshal as *const ()),
];


// portapi-live-aux-rs：10 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_live_aux_rs")]
#[used]
static KEEP_PORTAPI_LIVE_AUX_RS: [Keep; 10] = [
    Keep(portapi_live_aux_rs::rust_anything_call_portapi_live_aux_rs as *const ()),
    Keep(portapi_live_aux_rs::rust_anything_free_portapi_live_aux_rs as *const ()),
    Keep(portapi_live_aux_rs::rust_anything_t_portapi_live_aux_rs_PortLiveSchemeValid as *const ()),
    Keep(portapi_live_aux_rs::rust_anything_t_portapi_live_aux_rs_PortLiveValidURL as *const ()),
    Keep(portapi_live_aux_rs::rust_anything_w_portapi_live_aux_rs_PortFindLiveListDef as *const ()),
    Keep(portapi_live_aux_rs::rust_anything_w_portapi_live_aux_rs_PortFirstLiveString as *const ()),
    Keep(portapi_live_aux_rs::rust_anything_w_portapi_live_aux_rs_PortLiveGroupsFromLists as *const ()),
    Keep(portapi_live_aux_rs::rust_anything_w_portapi_live_aux_rs_PortLiveJSONURLs as *const ()),
    Keep(portapi_live_aux_rs::rust_anything_w_portapi_live_aux_rs_PortLiveTextHasAny as *const ()),
    Keep(portapi_live_aux_rs::rust_anything_w_portapi_live_aux_rs_PortSanitizeLiveHeaders as *const ()),
];


// portapi-live-parse-rs：9 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_live_parse_rs")]
#[used]
static KEEP_PORTAPI_LIVE_PARSE_RS: [Keep; 9] = [
    Keep(portapi_live_parse_rs::rust_anything_call_portapi_live_parse_rs as *const ()),
    Keep(portapi_live_parse_rs::rust_anything_free_portapi_live_parse_rs as *const ()),
    Keep(portapi_live_parse_rs::rust_anything_w_portapi_live_parse_rs_PortFilterLiveChannels as *const ()),
    Keep(portapi_live_parse_rs::rust_anything_w_portapi_live_parse_rs_PortLiveNameFromURL as *const ()),
    Keep(portapi_live_parse_rs::rust_anything_w_portapi_live_parse_rs_PortMergeLiveChannels as *const ()),
    Keep(portapi_live_parse_rs::rust_anything_w_portapi_live_parse_rs_PortParseLiveExtinf as *const ()),
    Keep(portapi_live_parse_rs::rust_anything_w_portapi_live_parse_rs_PortParseLiveJSON as *const ()),
    Keep(portapi_live_parse_rs::rust_anything_w_portapi_live_parse_rs_PortParseLivePlaylist as *const ()),
    Keep(portapi_live_parse_rs::rust_anything_w_portapi_live_parse_rs_PortParseLiveTXT as *const ()),
];


// portapi-liveepg-rs：12 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_liveepg_rs")]
#[used]
static KEEP_PORTAPI_LIVEEPG_RS: [Keep; 12] = [
    Keep(portapi_liveepg_rs::rust_anything_call_portapi_liveepg_rs as *const ()),
    Keep(portapi_liveepg_rs::rust_anything_free_portapi_liveepg_rs as *const ()),
    Keep(portapi_liveepg_rs::rust_anything_t_portapi_liveepg_rs_PortLiveChannelKey as *const ()),
    Keep(portapi_liveepg_rs::rust_anything_t_portapi_liveepg_rs_PortLiveChannelNormalize as *const ()),
    Keep(portapi_liveepg_rs::rust_anything_t_portapi_liveepg_rs_PortLiveEpgBuildChannel as *const ()),
    Keep(portapi_liveepg_rs::rust_anything_t_portapi_liveepg_rs_PortLiveEpgCacheKey as *const ()),
    Keep(portapi_liveepg_rs::rust_anything_t_portapi_liveepg_rs_PortLiveEpgHalfWidth as *const ()),
    Keep(portapi_liveepg_rs::rust_anything_t_portapi_liveepg_rs_PortLiveEpgProgramOf as *const ()),
    Keep(portapi_liveepg_rs::rust_anything_t_portapi_liveepg_rs_PortLiveEpgRequestRefs as *const ()),
    Keep(portapi_liveepg_rs::rust_anything_t_portapi_liveepg_rs_PortLiveHeaderCacheSuffix as *const ()),
    Keep(portapi_liveepg_rs::rust_anything_w_portapi_liveepg_rs_PortLiveEpgFirstText as *const ()),
    Keep(portapi_liveepg_rs::rust_anything_w_portapi_liveepg_rs_PortLiveEpgParseTime as *const ()),
];


// portapi-maccmsapi-rs：12 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_maccmsapi_rs")]
#[used]
static KEEP_PORTAPI_MACCMSAPI_RS: [Keep; 12] = [
    Keep(portapi_maccmsapi_rs::rust_anything_call_portapi_maccmsapi_rs as *const ()),
    Keep(portapi_maccmsapi_rs::rust_anything_free_portapi_maccmsapi_rs as *const ()),
    Keep(portapi_maccmsapi_rs::rust_anything_t_portapi_maccmsapi_rs_PortCatalogURL as *const ()),
    Keep(portapi_maccmsapi_rs::rust_anything_t_portapi_maccmsapi_rs_PortDramas as *const ()),
    Keep(portapi_maccmsapi_rs::rust_anything_t_portapi_maccmsapi_rs_PortFirstMediaURL as *const ()),
    Keep(portapi_maccmsapi_rs::rust_anything_t_portapi_maccmsapi_rs_PortSearchURL as *const ()),
    Keep(portapi_maccmsapi_rs::rust_anything_t_portapi_maccmsapi_rs_PortStripHTMLTags as *const ()),
    Keep(portapi_maccmsapi_rs::rust_anything_t_portapi_maccmsapi_rs_PortVodActors as *const ()),
    Keep(portapi_maccmsapi_rs::rust_anything_t_portapi_maccmsapi_rs_PortVodDurationSeconds as *const ()),
    Keep(portapi_maccmsapi_rs::rust_anything_t_portapi_maccmsapi_rs_PortVodIDString as *const ()),
    Keep(portapi_maccmsapi_rs::rust_anything_t_portapi_maccmsapi_rs_PortVodText as *const ()),
    Keep(portapi_maccmsapi_rs::rust_anything_t_portapi_maccmsapi_rs_PortVodTimeOnlineDate as *const ()),
];


// portapi-merge-rs：13 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_merge_rs")]
#[used]
static KEEP_PORTAPI_MERGE_RS: [Keep; 13] = [
    Keep(portapi_merge_rs::rust_anything_call_portapi_merge_rs as *const ()),
    Keep(portapi_merge_rs::rust_anything_free_portapi_merge_rs as *const ()),
    Keep(portapi_merge_rs::rust_anything_t_portapi_merge_rs_PortDramaProvider as *const ()),
    Keep(portapi_merge_rs::rust_anything_t_portapi_merge_rs_PortFirstHuangguoTitle as *const ()),
    Keep(portapi_merge_rs::rust_anything_t_portapi_merge_rs_PortHongguoSearchKeyword as *const ()),
    Keep(portapi_merge_rs::rust_anything_t_portapi_merge_rs_PortHongguoSearchText as *const ()),
    Keep(portapi_merge_rs::rust_anything_t_portapi_merge_rs_PortHongguoTitleSearchRank as *const ()),
    Keep(portapi_merge_rs::rust_anything_t_portapi_merge_rs_PortMergeDramaMetadata as *const ()),
    Keep(portapi_merge_rs::rust_anything_t_portapi_merge_rs_PortMergeHongguoSearchDramas as *const ()),
    Keep(portapi_merge_rs::rust_anything_t_portapi_merge_rs_PortProviderCanonical as *const ()),
    Keep(portapi_merge_rs::rust_anything_t_portapi_merge_rs_PortProviderKnownSource as *const ()),
    Keep(portapi_merge_rs::rust_anything_t_portapi_merge_rs_PortProviderSplitDramaID as *const ()),
    Keep(portapi_merge_rs::rust_anything_t_portapi_merge_rs_PortValueEmpty as *const ()),
];


// portapi-misc-small-rs：17 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_misc_small_rs")]
#[used]
static KEEP_PORTAPI_MISC_SMALL_RS: [Keep; 17] = [
    Keep(portapi_misc_small_rs::rust_anything_call_portapi_misc_small_rs as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_free_portapi_misc_small_rs as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortCencRequestRange as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortDuanjuChapter as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortDuanjuChapterKey as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortDuanjuEpisodeNumber as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortDuanjuHostOf as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortJoinNativeWarnings as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortLanURLHost as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortModuleDecrypt as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortNativeDownloadLocation as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortNativeLANPath as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortParseLegacyProtocol as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortProtectedCDNHost as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortValidLegacyToken as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortValidNativeRead as *const ()),
    Keep(portapi_misc_small_rs::rust_anything_t_portapi_misc_small_rs_PortValidateCDNAddresses as *const ()),
];


// portapi-misc-small2-rs：10 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_misc_small2_rs")]
#[used]
static KEEP_PORTAPI_MISC_SMALL2_RS: [Keep; 10] = [
    Keep(portapi_misc_small2_rs::rust_anything_call_portapi_misc_small2_rs as *const ()),
    Keep(portapi_misc_small2_rs::rust_anything_free_portapi_misc_small2_rs as *const ()),
    Keep(portapi_misc_small2_rs::rust_anything_t_portapi_misc_small2_rs_PortCSV as *const ()),
    Keep(portapi_misc_small2_rs::rust_anything_t_portapi_misc_small2_rs_PortDecodeModuleBase64 as *const ()),
    Keep(portapi_misc_small2_rs::rust_anything_t_portapi_misc_small2_rs_PortFriendlyError as *const ()),
    Keep(portapi_misc_small2_rs::rust_anything_t_portapi_misc_small2_rs_PortJsAESCBCDecrypt as *const ()),
    Keep(portapi_misc_small2_rs::rust_anything_t_portapi_misc_small2_rs_PortJsAESCBCEncrypt as *const ()),
    Keep(portapi_misc_small2_rs::rust_anything_t_portapi_misc_small2_rs_PortRewriteFetchTextURL as *const ()),
    Keep(portapi_misc_small2_rs::rust_anything_t_portapi_misc_small2_rs_PortSourceFromDramaID as *const ()),
    Keep(portapi_misc_small2_rs::rust_anything_t_portapi_misc_small2_rs_PortSourceName as *const ()),
];


// portapi-misc-small3-rs：15 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_misc_small3_rs")]
#[used]
static KEEP_PORTAPI_MISC_SMALL3_RS: [Keep; 15] = [
    Keep(portapi_misc_small3_rs::rust_anything_call_portapi_misc_small3_rs as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_free_portapi_misc_small3_rs as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortEffectiveJSModuleFileAddresses as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortEffectiveJSModuleIndexAddresses as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortLegacyCoverURL as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortNativeCoverReferer as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortNativeDNSSuspect as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortNewerModuleVersion as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortRedactConfiguredString as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortRehostProviderURL as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortRepairLegacyCoverURL as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortResolveProviderURL as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortSortProviderChapters as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortSourcesParseTime as *const ()),
    Keep(portapi_misc_small3_rs::rust_anything_t_portapi_misc_small3_rs_PortUniqueChapters as *const ()),
];


// portapi-misc-small4-rs：5 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_misc_small4_rs")]
#[used]
static KEEP_PORTAPI_MISC_SMALL4_RS: [Keep; 5] = [
    Keep(portapi_misc_small4_rs::rust_anything_call_portapi_misc_small4_rs as *const ()),
    Keep(portapi_misc_small4_rs::rust_anything_free_portapi_misc_small4_rs as *const ()),
    Keep(portapi_misc_small4_rs::rust_anything_t_portapi_misc_small4_rs_PortDefaultResourceSettings as *const ()),
    Keep(portapi_misc_small4_rs::rust_anything_t_portapi_misc_small4_rs_PortNativeResourceSettingsValidate as *const ()),
    Keep(portapi_misc_small4_rs::rust_anything_t_portapi_misc_small4_rs_PortNativeSaveErrorMessage as *const ()),
];


// portapi-models-rs：9 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_models_rs")]
#[used]
static KEEP_PORTAPI_MODELS_RS: [Keep; 9] = [
    Keep(portapi_models_rs::rust_anything_call_portapi_models_rs as *const ()),
    Keep(portapi_models_rs::rust_anything_free_portapi_models_rs as *const ()),
    Keep(portapi_models_rs::rust_anything_t_portapi_models_rs_PortChapterEpisodeString as *const ()),
    Keep(portapi_models_rs::rust_anything_t_portapi_models_rs_PortDisplayTitle as *const ()),
    Keep(portapi_models_rs::rust_anything_t_portapi_models_rs_PortNewChapter as *const ()),
    Keep(portapi_models_rs::rust_anything_t_portapi_models_rs_PortRawEpisode as *const ()),
    Keep(portapi_models_rs::rust_anything_t_portapi_models_rs_PortSanitizeText as *const ()),
    Keep(portapi_models_rs::rust_anything_t_portapi_models_rs_PortSortChapters as *const ()),
    Keep(portapi_models_rs::rust_anything_t_portapi_models_rs_PortUnmarshalDrama as *const ()),
];


// portapi-net-misc-rs：10 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_net_misc_rs")]
#[used]
static KEEP_PORTAPI_NET_MISC_RS: [Keep; 10] = [
    Keep(portapi_net_misc_rs::rust_anything_call_portapi_net_misc_rs as *const ()),
    Keep(portapi_net_misc_rs::rust_anything_free_portapi_net_misc_rs as *const ()),
    Keep(portapi_net_misc_rs::rust_anything_t_portapi_net_misc_rs_PortBrowserTransportMatchesHost as *const ()),
    Keep(portapi_net_misc_rs::rust_anything_t_portapi_net_misc_rs_PortHuangguoBrowserHeaders as *const ()),
    Keep(portapi_net_misc_rs::rust_anything_t_portapi_net_misc_rs_PortNativeDownloadRange as *const ()),
    Keep(portapi_net_misc_rs::rust_anything_t_portapi_net_misc_rs_PortNativeDownloadValidator as *const ()),
    Keep(portapi_net_misc_rs::rust_anything_t_portapi_net_misc_rs_PortNativeRecommendationKey as *const ()),
    Keep(portapi_net_misc_rs::rust_anything_t_portapi_net_misc_rs_PortParseAPIHosts as *const ()),
    Keep(portapi_net_misc_rs::rust_anything_t_portapi_net_misc_rs_PortProviderMediaReferer as *const ()),
    Keep(portapi_net_misc_rs::rust_anything_t_portapi_net_misc_rs_PortProviderSourceForURL as *const ()),
];


// portapi-netlimit-rs：10 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_netlimit_rs")]
#[used]
static KEEP_PORTAPI_NETLIMIT_RS: [Keep; 10] = [
    Keep(portapi_netlimit_rs::rust_anything_call_portapi_netlimit_rs as *const ()),
    Keep(portapi_netlimit_rs::rust_anything_free_portapi_netlimit_rs as *const ()),
    Keep(portapi_netlimit_rs::rust_anything_w_portapi_netlimit_rs_PortCatalogResponseBlockReason as *const ()),
    Keep(portapi_netlimit_rs::rust_anything_w_portapi_netlimit_rs_PortIsolatedBackoff as *const ()),
    Keep(portapi_netlimit_rs::rust_anything_w_portapi_netlimit_rs_PortLimiterConcurrencyClamp as *const ()),
    Keep(portapi_netlimit_rs::rust_anything_w_portapi_netlimit_rs_PortObserveBlockDelay as *const ()),
    Keep(portapi_netlimit_rs::rust_anything_w_portapi_netlimit_rs_PortObserveBlockSequence as *const ()),
    Keep(portapi_netlimit_rs::rust_anything_w_portapi_netlimit_rs_PortObserveGate as *const ()),
    Keep(portapi_netlimit_rs::rust_anything_w_portapi_netlimit_rs_PortRateLimitBackoffShared as *const ()),
    Keep(portapi_netlimit_rs::rust_anything_w_portapi_netlimit_rs_PortRequestBackoffError as *const ()),
];


// portapi-normalize-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_normalize_rs")]
#[used]
static KEEP_PORTAPI_NORMALIZE_RS: [Keep; 4] = [
    Keep(portapi_normalize_rs::rust_anything_call_portapi_normalize_rs as *const ()),
    Keep(portapi_normalize_rs::rust_anything_free_portapi_normalize_rs as *const ()),
    Keep(portapi_normalize_rs::rust_anything_w_portapi_normalize_rs_PortNativeDramaCategory as *const ()),
    Keep(portapi_normalize_rs::rust_anything_w_portapi_normalize_rs_PortNativeNormalize as *const ()),
];


// portapi-playback-routes-rs：5 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_playback_routes_rs")]
#[used]
static KEEP_PORTAPI_PLAYBACK_ROUTES_RS: [Keep; 5] = [
    Keep(portapi_playback_routes_rs::rust_anything_call_portapi_playback_routes_rs as *const ()),
    Keep(portapi_playback_routes_rs::rust_anything_free_portapi_playback_routes_rs as *const ()),
    Keep(portapi_playback_routes_rs::rust_anything_t_portapi_playback_routes_rs_PortNativePlaybackChoices as *const ()),
    Keep(portapi_playback_routes_rs::rust_anything_t_portapi_playback_routes_rs_PortNativeRouteLabels as *const ()),
    Keep(portapi_playback_routes_rs::rust_anything_t_portapi_playback_routes_rs_PortNativeRouteOfficial as *const ()),
];


// portapi-proxy-rs：5 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_proxy_rs")]
#[used]
static KEEP_PORTAPI_PROXY_RS: [Keep; 5] = [
    Keep(portapi_proxy_rs::rust_anything_call_portapi_proxy_rs as *const ()),
    Keep(portapi_proxy_rs::rust_anything_free_portapi_proxy_rs as *const ()),
    Keep(portapi_proxy_rs::rust_anything_w_portapi_proxy_rs_PortProxyFromEnvironment as *const ()),
    Keep(portapi_proxy_rs::rust_anything_w_portapi_proxy_rs_PortResourceSettingsValidate as *const ()),
    Keep(portapi_proxy_rs::rust_anything_w_portapi_proxy_rs_PortSystemProxyResolve as *const ()),
];


// portapi-rankings-core-rs：7 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_rankings_core_rs")]
#[used]
static KEEP_PORTAPI_RANKINGS_CORE_RS: [Keep; 7] = [
    Keep(portapi_rankings_core_rs::rust_anything_call_portapi_rankings_core_rs as *const ()),
    Keep(portapi_rankings_core_rs::rust_anything_free_portapi_rankings_core_rs as *const ()),
    Keep(portapi_rankings_core_rs::rust_anything_t_portapi_rankings_core_rs_PortFindRankingBoard as *const ()),
    Keep(portapi_rankings_core_rs::rust_anything_t_portapi_rankings_core_rs_PortProviderRankingPageFrom as *const ()),
    Keep(portapi_rankings_core_rs::rust_anything_t_portapi_rankings_core_rs_PortRankingBoards as *const ()),
    Keep(portapi_rankings_core_rs::rust_anything_t_portapi_rankings_core_rs_PortRankingDramaWithoutImages as *const ()),
    Keep(portapi_rankings_core_rs::rust_anything_t_portapi_rankings_core_rs_PortSinglePageRankingBoard as *const ()),
];


// portapi-rankings-douban-rs：6 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_rankings_douban_rs")]
#[used]
static KEEP_PORTAPI_RANKINGS_DOUBAN_RS: [Keep; 6] = [
    Keep(portapi_rankings_douban_rs::rust_anything_call_portapi_rankings_douban_rs as *const ()),
    Keep(portapi_rankings_douban_rs::rust_anything_free_portapi_rankings_douban_rs as *const ()),
    Keep(portapi_rankings_douban_rs::rust_anything_t_portapi_rankings_douban_rs_PortDoubanCardSubtitleYear as *const ()),
    Keep(portapi_rankings_douban_rs::rust_anything_t_portapi_rankings_douban_rs_PortDoubanCountLabel as *const ()),
    Keep(portapi_rankings_douban_rs::rust_anything_t_portapi_rankings_douban_rs_PortDoubanStatusRetryable as *const ()),
    Keep(portapi_rankings_douban_rs::rust_anything_t_portapi_rankings_douban_rs_PortParseDoubanRanking as *const ()),
];


// portapi-rankings-hongguo-doc-rs：5 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_rankings_hongguo_doc_rs")]
#[used]
static KEEP_PORTAPI_RANKINGS_HONGGUO_DOC_RS: [Keep; 5] = [
    Keep(portapi_rankings_hongguo_doc_rs::rust_anything_call_portapi_rankings_hongguo_doc_rs as *const ()),
    Keep(portapi_rankings_hongguo_doc_rs::rust_anything_free_portapi_rankings_hongguo_doc_rs as *const ()),
    Keep(portapi_rankings_hongguo_doc_rs::rust_anything_t_portapi_rankings_hongguo_doc_rs_PortHongguoRankingDramaID as *const ()),
    Keep(portapi_rankings_hongguo_doc_rs::rust_anything_t_portapi_rankings_hongguo_doc_rs_PortHongguoRankingURLPage as *const ()),
    Keep(portapi_rankings_hongguo_doc_rs::rust_anything_t_portapi_rankings_hongguo_doc_rs_PortParseHongguoRanking as *const ()),
];


// portapi-rankings-hongguo-rs：8 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_rankings_hongguo_rs")]
#[used]
static KEEP_PORTAPI_RANKINGS_HONGGUO_RS: [Keep; 8] = [
    Keep(portapi_rankings_hongguo_rs::rust_anything_call_portapi_rankings_hongguo_rs as *const ()),
    Keep(portapi_rankings_hongguo_rs::rust_anything_free_portapi_rankings_hongguo_rs as *const ()),
    Keep(portapi_rankings_hongguo_rs::rust_anything_t_portapi_rankings_hongguo_rs_PortCoverPathFromAny as *const ()),
    Keep(portapi_rankings_hongguo_rs::rust_anything_t_portapi_rankings_hongguo_rs_PortHongguoCoverAddress as *const ()),
    Keep(portapi_rankings_hongguo_rs::rust_anything_t_portapi_rankings_hongguo_rs_PortMapString as *const ()),
    Keep(portapi_rankings_hongguo_rs::rust_anything_t_portapi_rankings_hongguo_rs_PortMapStringSlice as *const ()),
    Keep(portapi_rankings_hongguo_rs::rust_anything_t_portapi_rankings_hongguo_rs_PortParseHongguoRankingData as *const ()),
    Keep(portapi_rankings_hongguo_rs::rust_anything_t_portapi_rankings_hongguo_rs_PortParseRouterData as *const ()),
];


// portapi-rankings-huangdou-rs：9 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_rankings_huangdou_rs")]
#[used]
static KEEP_PORTAPI_RANKINGS_HUANGDOU_RS: [Keep; 9] = [
    Keep(portapi_rankings_huangdou_rs::rust_anything_call_portapi_rankings_huangdou_rs as *const ()),
    Keep(portapi_rankings_huangdou_rs::rust_anything_free_portapi_rankings_huangdou_rs as *const ()),
    Keep(portapi_rankings_huangdou_rs::rust_anything_t_portapi_rankings_huangdou_rs_PortHuangdouDramaFromMap as *const ()),
    Keep(portapi_rankings_huangdou_rs::rust_anything_t_portapi_rankings_huangdou_rs_PortHuangdouVIPFlag as *const ()),
    Keep(portapi_rankings_huangdou_rs::rust_anything_t_portapi_rankings_huangdou_rs_PortNormalizeDate as *const ()),
    Keep(portapi_rankings_huangdou_rs::rust_anything_t_portapi_rankings_huangdou_rs_PortNormalizeViews as *const ()),
    Keep(portapi_rankings_huangdou_rs::rust_anything_t_portapi_rankings_huangdou_rs_PortParseHuangdouRanking as *const ()),
    Keep(portapi_rankings_huangdou_rs::rust_anything_t_portapi_rankings_huangdou_rs_PortRankingReleaseDate as *const ()),
    Keep(portapi_rankings_huangdou_rs::rust_anything_t_portapi_rankings_huangdou_rs_PortReleaseStatusFromRemark as *const ()),
];


// portapi-runtime-hosts-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_runtime_hosts_rs")]
#[used]
static KEEP_PORTAPI_RUNTIME_HOSTS_RS: [Keep; 4] = [
    Keep(portapi_runtime_hosts_rs::rust_anything_call_portapi_runtime_hosts_rs as *const ()),
    Keep(portapi_runtime_hosts_rs::rust_anything_free_portapi_runtime_hosts_rs as *const ()),
    Keep(portapi_runtime_hosts_rs::rust_anything_w_portapi_runtime_hosts_rs_PortNativeResolveCacheKey as *const ()),
    Keep(portapi_runtime_hosts_rs::rust_anything_w_portapi_runtime_hosts_rs_PortSanitizeProviderHosts as *const ()),
];


// portapi-runtime-normalize-rs：10 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_runtime_normalize_rs")]
#[used]
static KEEP_PORTAPI_RUNTIME_NORMALIZE_RS: [Keep; 10] = [
    Keep(portapi_runtime_normalize_rs::rust_anything_call_portapi_runtime_normalize_rs as *const ()),
    Keep(portapi_runtime_normalize_rs::rust_anything_free_portapi_runtime_normalize_rs as *const ()),
    Keep(portapi_runtime_normalize_rs::rust_anything_t_portapi_runtime_normalize_rs_PortFlexDurationSeconds as *const ()),
    Keep(portapi_runtime_normalize_rs::rust_anything_t_portapi_runtime_normalize_rs_PortNativeDramaCategory as *const ()),
    Keep(portapi_runtime_normalize_rs::rust_anything_t_portapi_runtime_normalize_rs_PortNativeNormalize as *const ()),
    Keep(portapi_runtime_normalize_rs::rust_anything_t_portapi_runtime_normalize_rs_PortNativeText as *const ()),
    Keep(portapi_runtime_normalize_rs::rust_anything_t_portapi_runtime_normalize_rs_PortProviderReleaseDate as *const ()),
    Keep(portapi_runtime_normalize_rs::rust_anything_t_portapi_runtime_normalize_rs_PortSanitizeSourceMirrorList as *const ()),
    Keep(portapi_runtime_normalize_rs::rust_anything_t_portapi_runtime_normalize_rs_PortSanitizeText as *const ()),
    Keep(portapi_runtime_normalize_rs::rust_anything_t_portapi_runtime_normalize_rs_PortValidSourceBaseURL as *const ()),
];


// portapi-runtime-rs：6 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_runtime_rs")]
#[used]
static KEEP_PORTAPI_RUNTIME_RS: [Keep; 6] = [
    Keep(portapi_runtime_rs::rust_anything_call_portapi_runtime_rs as *const ()),
    Keep(portapi_runtime_rs::rust_anything_free_portapi_runtime_rs as *const ()),
    Keep(portapi_runtime_rs::rust_anything_w_portapi_runtime_rs_PortFlexDurationSeconds as *const ()),
    Keep(portapi_runtime_rs::rust_anything_w_portapi_runtime_rs_PortNativeText as *const ()),
    Keep(portapi_runtime_rs::rust_anything_w_portapi_runtime_rs_PortSanitizeSourceMirrorList as *const ()),
    Keep(portapi_runtime_rs::rust_anything_w_portapi_runtime_rs_PortValidSourceBaseURL as *const ()),
];


// portapi-sort-rs：4 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_sort_rs")]
#[used]
static KEEP_PORTAPI_SORT_RS: [Keep; 4] = [
    Keep(portapi_sort_rs::rust_anything_call_portapi_sort_rs as *const ()),
    Keep(portapi_sort_rs::rust_anything_free_portapi_sort_rs as *const ()),
    Keep(portapi_sort_rs::rust_anything_t_portapi_sort_rs_PortProviderReleaseDate as *const ()),
    Keep(portapi_sort_rs::rust_anything_t_portapi_sort_rs_PortProviderTimestampDate as *const ()),
];


// portapi-sortmeta-rs：5 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_sortmeta_rs")]
#[used]
static KEEP_PORTAPI_SORTMETA_RS: [Keep; 5] = [
    Keep(portapi_sortmeta_rs::rust_anything_call_portapi_sortmeta_rs as *const ()),
    Keep(portapi_sortmeta_rs::rust_anything_free_portapi_sortmeta_rs as *const ()),
    Keep(portapi_sortmeta_rs::rust_anything_t_portapi_sortmeta_rs_PortHongguoHeatScore as *const ()),
    Keep(portapi_sortmeta_rs::rust_anything_t_portapi_sortmeta_rs_PortHongguoHeatText as *const ()),
    Keep(portapi_sortmeta_rs::rust_anything_t_portapi_sortmeta_rs_PortHongguoLabelDate as *const ()),
];


// portapi-sources-rs：8 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_sources_rs")]
#[used]
static KEEP_PORTAPI_SOURCES_RS: [Keep; 8] = [
    Keep(portapi_sources_rs::rust_anything_call_portapi_sources_rs as *const ()),
    Keep(portapi_sources_rs::rust_anything_free_portapi_sources_rs as *const ()),
    Keep(portapi_sources_rs::rust_anything_t_portapi_sources_rs_PortSourceNextPage as *const ()),
    Keep(portapi_sources_rs::rust_anything_t_portapi_sources_rs_PortSourcePendingMetadata as *const ()),
    Keep(portapi_sources_rs::rust_anything_t_portapi_sources_rs_PortSourceRecordRestore as *const ()),
    Keep(portapi_sources_rs::rust_anything_t_portapi_sources_rs_PortSourceStartGate as *const ()),
    Keep(portapi_sources_rs::rust_anything_t_portapi_sources_rs_PortSourceStatus as *const ()),
    Keep(portapi_sources_rs::rust_anything_t_portapi_sources_rs_PortSourceTaskFinish as *const ()),
];


// portapi-stream-cache-rs：5 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_stream_cache_rs")]
#[used]
static KEEP_PORTAPI_STREAM_CACHE_RS: [Keep; 5] = [
    Keep(portapi_stream_cache_rs::rust_anything_call_portapi_stream_cache_rs as *const ()),
    Keep(portapi_stream_cache_rs::rust_anything_free_portapi_stream_cache_rs as *const ()),
    Keep(portapi_stream_cache_rs::rust_anything_w_portapi_stream_cache_rs_PortNativeCacheTotal as *const ()),
    Keep(portapi_stream_cache_rs::rust_anything_w_portapi_stream_cache_rs_PortNativeCacheableAsset as *const ()),
    Keep(portapi_stream_cache_rs::rust_anything_w_portapi_stream_cache_rs_PortParseNativeRange as *const ()),
];


// portapi-stream-diag-rs：6 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_stream_diag_rs")]
#[used]
static KEEP_PORTAPI_STREAM_DIAG_RS: [Keep; 6] = [
    Keep(portapi_stream_diag_rs::rust_anything_call_portapi_stream_diag_rs as *const ()),
    Keep(portapi_stream_diag_rs::rust_anything_free_portapi_stream_diag_rs as *const ()),
    Keep(portapi_stream_diag_rs::rust_anything_w_portapi_stream_diag_rs_PortPlaylistKind as *const ()),
    Keep(portapi_stream_diag_rs::rust_anything_w_portapi_stream_diag_rs_PortStreamError as *const ()),
    Keep(portapi_stream_diag_rs::rust_anything_w_portapi_stream_diag_rs_PortStreamID as *const ()),
    Keep(portapi_stream_diag_rs::rust_anything_w_portapi_stream_diag_rs_PortStreamTarget as *const ()),
];


// portapi-stream-rewrite-rs：7 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_stream_rewrite_rs")]
#[used]
static KEEP_PORTAPI_STREAM_REWRITE_RS: [Keep; 7] = [
    Keep(portapi_stream_rewrite_rs::rust_anything_call_portapi_stream_rewrite_rs as *const ()),
    Keep(portapi_stream_rewrite_rs::rust_anything_free_portapi_stream_rewrite_rs as *const ()),
    Keep(portapi_stream_rewrite_rs::rust_anything_t_portapi_stream_rewrite_rs_PortNativeManifestCached as *const ()),
    Keep(portapi_stream_rewrite_rs::rust_anything_t_portapi_stream_rewrite_rs_PortNativeManifestStore as *const ()),
    Keep(portapi_stream_rewrite_rs::rust_anything_t_portapi_stream_rewrite_rs_PortNativeManifestVOD as *const ()),
    Keep(portapi_stream_rewrite_rs::rust_anything_t_portapi_stream_rewrite_rs_PortNativeManifestValidator as *const ()),
    Keep(portapi_stream_rewrite_rs::rust_anything_t_portapi_stream_rewrite_rs_PortNativeRewrite as *const ()),
];


// portapi-stream-rs：5 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_stream_rs")]
#[used]
static KEEP_PORTAPI_STREAM_RS: [Keep; 5] = [
    Keep(portapi_stream_rs::rust_anything_call_portapi_stream_rs as *const ()),
    Keep(portapi_stream_rs::rust_anything_free_portapi_stream_rs as *const ()),
    Keep(portapi_stream_rs::rust_anything_t_portapi_stream_rs_PortNativePlaylistGlobalTag as *const ()),
    Keep(portapi_stream_rs::rust_anything_w_portapi_stream_rs_PortNativePruneAdSegments as *const ()),
    Keep(portapi_stream_rs::rust_anything_w_portapi_stream_rs_PortNativeRenewedURL as *const ()),
];


// portapi-suggest-rs：3 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_suggest_rs")]
#[used]
static KEEP_PORTAPI_SUGGEST_RS: [Keep; 3] = [
    Keep(portapi_suggest_rs::rust_anything_call_portapi_suggest_rs as *const ()),
    Keep(portapi_suggest_rs::rust_anything_free_portapi_suggest_rs as *const ()),
    Keep(portapi_suggest_rs::rust_anything_w_portapi_suggest_rs_PortNativeParseSuggestions as *const ()),
];


// portapi-webdav-rs：7 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_webdav_rs")]
#[used]
static KEEP_PORTAPI_WEBDAV_RS: [Keep; 7] = [
    Keep(portapi_webdav_rs::rust_anything_call_portapi_webdav_rs as *const ()),
    Keep(portapi_webdav_rs::rust_anything_free_portapi_webdav_rs as *const ()),
    Keep(portapi_webdav_rs::rust_anything_t_portapi_webdav_rs_PortWebdavEnvelopeHead as *const ()),
    Keep(portapi_webdav_rs::rust_anything_w_portapi_webdav_rs_PortWebdavLoopbackHost as *const ()),
    Keep(portapi_webdav_rs::rust_anything_w_portapi_webdav_rs_PortWebdavOpen as *const ()),
    Keep(portapi_webdav_rs::rust_anything_w_portapi_webdav_rs_PortWebdavParentDirs as *const ()),
    Keep(portapi_webdav_rs::rust_anything_w_portapi_webdav_rs_PortWebdavSeal as *const ()),
];


// portapi-webmedia-rs：8 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_webmedia_rs")]
#[used]
static KEEP_PORTAPI_WEBMEDIA_RS: [Keep; 8] = [
    Keep(portapi_webmedia_rs::rust_anything_call_portapi_webmedia_rs as *const ()),
    Keep(portapi_webmedia_rs::rust_anything_free_portapi_webmedia_rs as *const ()),
    Keep(portapi_webmedia_rs::rust_anything_t_portapi_webmedia_rs_PortAbsolute as *const ()),
    Keep(portapi_webmedia_rs::rust_anything_t_portapi_webmedia_rs_PortDecodeUnicode as *const ()),
    Keep(portapi_webmedia_rs::rust_anything_t_portapi_webmedia_rs_PortEpisodeNumber as *const ()),
    Keep(portapi_webmedia_rs::rust_anything_t_portapi_webmedia_rs_PortM3U8Duration as *const ()),
    Keep(portapi_webmedia_rs::rust_anything_t_portapi_webmedia_rs_PortNormalizePlaybackURL as *const ()),
    Keep(portapi_webmedia_rs::rust_anything_t_portapi_webmedia_rs_PortPlayerURL as *const ()),
];


// portapi-xbpq-dom-rs：7 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_xbpq_dom_rs")]
#[used]
static KEEP_PORTAPI_XBPQ_DOM_RS: [Keep; 7] = [
    Keep(portapi_xbpq_dom_rs::rust_anything_call_portapi_xbpq_dom_rs as *const ()),
    Keep(portapi_xbpq_dom_rs::rust_anything_free_portapi_xbpq_dom_rs as *const ()),
    Keep(portapi_xbpq_dom_rs::rust_anything_t_portapi_xbpq_dom_rs_PortHTMLText as *const ()),
    Keep(portapi_xbpq_dom_rs::rust_anything_t_portapi_xbpq_dom_rs_PortXbpqParseSelector as *const ()),
    Keep(portapi_xbpq_dom_rs::rust_anything_t_portapi_xbpq_dom_rs_PortXbpqParseSelectorPart as *const ()),
    Keep(portapi_xbpq_dom_rs::rust_anything_t_portapi_xbpq_dom_rs_PortXbpqSelectorFirstString as *const ()),
    Keep(portapi_xbpq_dom_rs::rust_anything_t_portapi_xbpq_dom_rs_PortXbpqSelectorStrings as *const ()),
];


// portapi-xbpq-maccms-rs：16 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_xbpq_maccms_rs")]
#[used]
static KEEP_PORTAPI_XBPQ_MACCMS_RS: [Keep; 16] = [
    Keep(portapi_xbpq_maccms_rs::rust_anything_call_portapi_xbpq_maccms_rs as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_free_portapi_xbpq_maccms_rs as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsCardCover as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsCleanTitle as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsDecryptPlayerURL as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsDetailCandidates as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsDetailCategory as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsDetailCover as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsDetailIntro as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsDetailTitle as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsIframeBase64URL as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsPlayerFields as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsPlayerURL as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsStyleCover as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsTitleTailIsSeo as *const ()),
    Keep(portapi_xbpq_maccms_rs::rust_anything_t_portapi_xbpq_maccms_rs_PortMaccmsUnescapeJS as *const ()),
];


// portapi-xbpq-rs：69 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_xbpq_rs")]
#[used]
static KEEP_PORTAPI_XBPQ_RS: [Keep; 69] = [
    Keep(portapi_xbpq_rs::rust_anything_call_portapi_xbpq_rs as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_free_portapi_xbpq_rs as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortDedupeStrings as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortMaccmsDecodeUnicode as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortMaccmsNormalizePlaybackURL as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortMaccmsSourceIDFromURL as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortParseXBPQRule as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqAgent as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqApplyStepOnce as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqApplyStepScan as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqArrayMismatchHint as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqBase64Wrapper as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqCategoryURL as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqCleanEmptySegments as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqCleanText as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqComposeSpec as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqConcatCut as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqCutOnce as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqDecodeBase64Segment as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqEpisodes as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqExtractLongText as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqField as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqFinishSegment as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqFormatHeaderSet as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqHeaderSetWithToken as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqHeaderValue as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqHomeURL as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqHostOrigin as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqIDFromLink as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqIsJSONPattern as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqJSONArrayItems as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqJSONField as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqJSONLikely as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqJSONPathRaw as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqJSONPathValue as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqJSONStringValue as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqJoinLink as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqJumpCandidates as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqJumpValue as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqLinkFromID as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqList as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqMatchEnd as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqMatchStart as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqMediaToProvider as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqMergeHeaders as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqMergeLongText as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqNormalizeKey as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqNormalizeValue as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqOrderItems as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqParseHeaderSet as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqParseSteps as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqPlayReferer as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqRenderURL as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqRuleCategories as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqRuleWithToken as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqSplitList as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqSplitSpec as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqSplitTopLevelPlus as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqSplitUnescaped as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqStringValue as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqTokenAccessPath as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqTokenRefreshEndpoint as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqTokenRefreshPath as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqTokenRefreshValue as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqTrimModifier as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqTrimTrailingComma as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqUnescape as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqUserAgent as *const ()),
    Keep(portapi_xbpq_rs::rust_anything_t_portapi_xbpq_rs_PortXbpqValidHeaderName as *const ()),
];


// portapi-yeguo-rs：14 个导出符号，由 gen_rust_combined.py 生成。
#[cfg(feature = "portapi_yeguo_rs")]
#[used]
static KEEP_PORTAPI_YEGUO_RS: [Keep; 14] = [
    Keep(portapi_yeguo_rs::rust_anything_call_portapi_yeguo_rs as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_free_portapi_yeguo_rs as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_t_portapi_yeguo_rs_PortYeguoCatalogPageFrom as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_t_portapi_yeguo_rs_PortYeguoCatalogRequest as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_t_portapi_yeguo_rs_PortYeguoCategoriesFrom as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_t_portapi_yeguo_rs_PortYeguoDetailFrom as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_t_portapi_yeguo_rs_PortYeguoDramaFromMap as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_t_portapi_yeguo_rs_PortYeguoEpisodePage as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_t_portapi_yeguo_rs_PortYeguoFlag as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_t_portapi_yeguo_rs_PortYeguoMediaFrom as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_t_portapi_yeguo_rs_PortYeguoMediaQuality as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_t_portapi_yeguo_rs_PortYeguoMediaRequest as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_t_portapi_yeguo_rs_PortYeguoValidCategory as *const ()),
    Keep(portapi_yeguo_rs::rust_anything_w_portapi_yeguo_rs_PortYeguoFirstPresent as *const ()),
];

