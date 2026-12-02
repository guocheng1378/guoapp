package core

import (
	"context"
	"errors"
	"time"
)

func nativeNeedsExtraMetadata(drama nativeDrama) bool {
	return drama.Source == sourceHongguo && drama.OnlineDate == "" ||
		drama.Source == sourceHuangdou && (drama.Heat == "" || drama.VIP == nil)
}

func (engine *nativeEngine) nativeExtraMetadata(ctx context.Context, drama nativeDrama) (nativeDrama, error) {
	source, id, valid := splitProviderDramaID(drama.ID)
	if !valid {
		return drama, errors.New("剧集信息无效")
	}
	// 模块站源：由模块补充元数据（模块没提供则回退内置实现）。
	if metadata, ok := moduleCapabilityProvider(source).(moduleMetadataProvider); ok {
		needed, neededErr := metadata.ModuleNeedsExtraMetadata(ctx, engine.downloader.host(), providerDramaFromNative(drama))
		if errors.Is(neededErr, errModuleCapabilityUnsupported) {
			// 模块只导出 extraMetadata、没导出 needsExtraMetadata：直接尝试
			// 补充，否则这条链路永远走不到 extraMetadata（上线日期/评分丢失）。
			needed = true
		} else if neededErr != nil {
			return drama, neededErr
		}
		if needed {
			patch, patchErr := metadata.ModuleExtraMetadata(ctx, engine.downloader.host(), providerDramaFromNative(drama), id)
			if !errors.Is(patchErr, errModuleCapabilityUnsupported) {
				if patchErr != nil {
					return drama, patchErr
				}
				return mergeNativeDrama(drama, nativeNormalize(patch)), nil
			}
		}
	}
	if !nativeNeedsExtraMetadata(drama) {
		return drama, nil
	}
	ctx, cancel := context.WithTimeout(context.WithValue(ctx, backgroundCatalogKey{}, true), 15*time.Second)
	defer cancel()
	var raw Drama
	switch source {
	}
	if raw.ID == drama.ID {
		drama = mergeNativeDrama(drama, nativeNormalize(raw))
	}
	return drama, ctx.Err()
}

func (engine *nativeEngine) nativeMetadata(ctx context.Context, drama nativeDrama) (any, error) {
	fresh, err := engine.nativeExtraMetadata(ctx, drama)
	if err != nil {
		return nil, err
	}
	warning := ""
	if err := engine.saveDetailMetadata(fresh); err != nil {
		warning = err.Error()
	}
	return map[string]any{"drama": fresh, "warning": warning}, nil
}
