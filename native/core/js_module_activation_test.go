package core

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"testing"
)

// 用与服务端 server.py module_encrypt() 相同的格式构造密文：
// GCM1 + nonce(12) + AES-256-GCM 密文（含 tag）
func encryptGCM1ForTest(t *testing.T, plain []byte) []byte {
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
	if _, err := rand.Read(nonce); err != nil {
		t.Fatal(err)
	}
	out := append([]byte("GCM1"), nonce...)
	return aead.Seal(out, nonce, plain, nil)
}

func TestActivationGateModuleDecrypt(t *testing.T) {
	plain := []byte(`{"format":1,"modules":[{"id":"hongguo","version":"1.0.6"}]}`)
	got, err := moduleDecrypt(encryptGCM1ForTest(t, plain))
	if err != nil {
		t.Fatalf("decrypt: %v", err)
	}
	if string(got) != string(plain) {
		t.Fatalf("明文不符: got %q want %q", got, plain)
	}
}

func TestActivationGatePlainPassthrough(t *testing.T) {
	for _, raw := range [][]byte{
		[]byte(`{"format":1,"modules":[]}`),
		[]byte("plain text no header"),
		{},
	} {
		got, err := moduleDecrypt(raw)
		if err != nil {
			t.Fatalf("明文直通不应报错: %v", err)
		}
		if string(got) != string(raw) {
			t.Fatalf("明文被改动: got %q want %q", got, raw)
		}
	}
	// 疑似密文头但太短：应报错而非静默放行（对齐官方实现）。
	if _, err := moduleDecrypt([]byte("GCM1short")); err == nil {
		t.Fatal("损坏的 GCM1 密文应报错")
	}
}

func TestModuleGateToken(t *testing.T) {
	setJSModuleGateToken("  token-abc  ")
	if got := currentJSModuleGateToken(); got != "token-abc" {
		t.Fatalf("trim 失败: %q", got)
	}
	setJSModuleGateToken("")
	if got := currentJSModuleGateToken(); got != "" {
		t.Fatalf("空 token 应清空: %q", got)
	}
}
