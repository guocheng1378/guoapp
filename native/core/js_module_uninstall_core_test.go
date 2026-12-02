package core

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"

	"duanjuapp/native/provider"
)

// 在线红果模块以同 id 覆盖内置源，卸载后必须恢复内置红果，否则
// provider 表里没有红果，首页/播放全部失效（「卸载了也不能播放」）。
func TestUninstallHongguoModuleKeepsBuiltinSource(t *testing.T) {
	dir := t.TempDir()
	engine := &nativeEngine{directory: dir}
	root := filepath.Join(dir, "modules")
	manifest := JSModuleManifest{
		ID: sourceHongguo, Name: "红果", Version: "1.0.4", API: jsModuleAPIVersion,
		Runtime: jsModuleRuntimeJS, Family: "huangguo", Category: "shortDrama",
	}
	raw, _ := json.Marshal(manifest)
	script := `function categories(){return [{id:"",name:"全部"}];} module.exports={categories:categories};`
	if err := writeJSModuleDir(root, sourceHongguo, raw, []byte(script)); err != nil {
		t.Fatal(err)
	}
	previous, had := provider.Get(sourceHongguo)
	if !had {
		t.Fatal("内置红果初始应存在")
	}
	defer func() {
		if had {
			provider.Register(previous)
		}
	}()

	jsModuleRootPath = root
	if _, err := RegisterJSModules(&Downloader{}, root); err != nil {
		t.Fatal(err)
	}
	entry, ok := provider.Get(sourceHongguo)
	if !ok {
		t.Fatal("模块安装后红果应在注册表")
	}
	if _, isModule := entry.(*jsModuleProvider); !isModule {
		t.Fatal("在线模块应覆盖红果 provider")
	}

	if _, err := engine.nativeJSModuleUninstall(sourceHongguo); err != nil {
		t.Fatal(err)
	}
	entry, ok = provider.Get(sourceHongguo)
	if !ok {
		t.Fatal("卸载后红果内置源消失（不能播放根因）")
	}
	if entry.Spec().Family != provider.FamilyHuangguo {
		t.Fatal("恢复后红果 family 不符")
	}
	if _, isModule := entry.(*jsModuleProvider); isModule {
		t.Fatal("卸载后不应仍是模块 provider")
	}
	if _, err := os.Stat(filepath.Join(root, sourceHongguo)); !os.IsNotExist(err) {
		t.Fatal("模块目录未删除")
	}
}
