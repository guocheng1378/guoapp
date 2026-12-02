package core

import (
	"bytes"
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"io"
	"testing"
)

// 用与 moduleDecrypt 相同的密钥和格式加密，生成测试密文。
func encryptForTest(t *testing.T, plain []byte) []byte {
	t.Helper()
	block, err := aes.NewCipher(moduleEncKey)
	if err != nil {
		t.Fatal(err)
	}
	aead, err := cipher.NewGCM(block)
	if err != nil {
		t.Fatal(err)
	}
	nonce := make([]byte, 12)
	if _, err := io.ReadFull(rand.Reader, nonce); err != nil {
		t.Fatal(err)
	}
	out := append([]byte{}, moduleEncMagic...)
	out = append(out, nonce...)
	out = aead.Seal(out, nonce, plain, nil)
	return out
}

func TestModuleDecryptPlainPassthrough(t *testing.T) {
	plain := []byte(`module.exports = { x: 1 };`)
	got, err := moduleDecrypt(plain)
	if err != nil {
		t.Fatalf("明文不应报错: %v", err)
	}
	if !bytes.Equal(got, plain) {
		t.Fatalf("明文应原样返回: %q", got)
	}
}

func TestModuleDecryptCiphertext(t *testing.T) {
	plain := []byte(`module.exports = { categories: function(){return [];} };`)
	enc := encryptForTest(t, plain)
	got, err := moduleDecrypt(enc)
	if err != nil {
		t.Fatalf("解密失败: %v", err)
	}
	if !bytes.Equal(got, plain) {
		t.Fatalf("解密结果不符: %q", got)
	}
}

func TestModuleDecryptRejectsTampered(t *testing.T) {
	plain := []byte(`module.exports = {};`)
	enc := encryptForTest(t, plain)
	enc[len(enc)-1] ^= 0xff // 篡改 tag
	if _, err := moduleDecrypt(enc); err == nil {
		t.Fatal("篡改密文应报错")
	}
}

func TestModuleDecryptRejectsTruncated(t *testing.T) {
	if _, err := moduleDecrypt([]byte("GCM1short")); err == nil {
		t.Fatal("截断密文应报错")
	}
}

// encryptWithKeyForTest 用任意 32 字节密钥按 GCM1 格式加密（模拟服务端按设备加密）。
func encryptWithKeyForTest(t *testing.T, plain, key []byte) []byte {
	t.Helper()
	block, err := aes.NewCipher(key)
	if err != nil {
		t.Fatal(err)
	}
	aead, err := cipher.NewGCM(block)
	if err != nil {
		t.Fatal(err)
	}
	nonce := make([]byte, 12)
	if _, err := io.ReadFull(rand.Reader, nonce); err != nil {
		t.Fatal(err)
	}
	out := append([]byte{}, moduleEncMagic...)
	out = append(out, nonce...)
	out = aead.Seal(out, nonce, plain, nil)
	return out
}

// 设备密钥在场 + token 在场：设备密文优先用设备密钥解开。
func TestModuleDecryptForRequestDeviceKey(t *testing.T) {
	plain := []byte(`module.exports = { device: true };`)
	deviceKey := bytes.Repeat([]byte{0x42}, 32)
	setJSModuleDeviceToken("dtok", "DEV01")
	setJSModuleDeviceKey(deviceKey)
	defer func() { setJSModuleDeviceToken("", ""); setJSModuleDeviceKey(nil) }()

	enc := encryptWithKeyForTest(t, plain, deviceKey)
	got, err := moduleDecryptForRequest(enc)
	if err != nil {
		t.Fatalf("设备密钥解密失败: %v", err)
	}
	if !bytes.Equal(got, plain) {
		t.Fatalf("解密结果不符: %q", got)
	}
}

// 设备密钥在场但密文是全局密钥（过渡期）：回落全局密钥仍能解开。
func TestModuleDecryptForRequestFallbackGlobal(t *testing.T) {
	plain := []byte(`module.exports = { legacy: true };`)
	setJSModuleDeviceToken("dtok", "DEV01")
	setJSModuleDeviceKey(bytes.Repeat([]byte{0x42}, 32))
	defer func() { setJSModuleDeviceToken("", ""); setJSModuleDeviceKey(nil) }()

	got, err := moduleDecryptForRequest(encryptForTest(t, plain))
	if err != nil {
		t.Fatalf("全局密钥兜底失败: %v", err)
	}
	if !bytes.Equal(got, plain) {
		t.Fatalf("解密结果不符: %q", got)
	}
}

// 无 token（未激活/已吊销）：即使设备密钥残留也不启用，走全局密钥路径。
func TestModuleDecryptForRequestNoTokenSkipsDeviceKey(t *testing.T) {
	plain := []byte(`module.exports = { locked: true };`)
	setJSModuleDeviceToken("", "")
	setJSModuleDeviceKey(bytes.Repeat([]byte{0x42}, 32))
	defer func() { setJSModuleDeviceKey(nil) }()

	// 设备密文在无 token 时解不开（走全局密钥报错），不会误用设备密钥。
	if _, err := moduleDecryptForRequest(encryptWithKeyForTest(t, plain, bytes.Repeat([]byte{0x42}, 32))); err == nil {
		t.Fatal("无 token 时不应启用设备密钥")
	}
	// 全局密文照常解开。
	got, err := moduleDecryptForRequest(encryptForTest(t, plain))
	if err != nil || !bytes.Equal(got, plain) {
		t.Fatalf("无 token 全局密文应照常解开: %v", err)
	}
}

// 明文透传：设备密钥路径下明文（内置模块）原样返回。
func TestModuleDecryptForRequestPlainPassthrough(t *testing.T) {
	plain := []byte(`module.exports = { plain: 1 };`)
	setJSModuleDeviceToken("dtok", "DEV01")
	setJSModuleDeviceKey(bytes.Repeat([]byte{0x42}, 32))
	defer func() { setJSModuleDeviceToken("", ""); setJSModuleDeviceKey(nil) }()

	got, err := moduleDecryptForRequest(plain)
	if err != nil || !bytes.Equal(got, plain) {
		t.Fatalf("明文应原样返回: %v %q", err, got)
	}
}
