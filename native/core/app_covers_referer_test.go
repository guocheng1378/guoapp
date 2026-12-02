package core

import (
    "context"
    "net/http"
    "net/http/httptest"
    "testing"
)

func TestNativeCoverRefererSanitized(t *testing.T) {
    var gotReferer string
    var gotRefererOK bool
    srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
        vals, ok := r.Header["Referer"]
        gotRefererOK = ok && len(vals) > 0
        if gotRefererOK {
            gotReferer = vals[0]
        }
        w.Header().Set("Content-Type", "image/jpeg")
        w.Write([]byte("\xff\xd8\xff\xe0JFIF"))
    }))
    defer srv.Close()

    d := &Downloader{client: &http.Client{}}
    cache := &nativeCoverCache{downloader: d}

    cases := []struct {
        name      string
        referer   string
        wantSet   bool
    }{
        {"malformed slash", "/", false},
        {"literal null", "null", false},
        {"relative", "example.com/path", false},
        {"empty", "", false},
        {"valid https", "https://hongguoduanju.com/", true},
        {"valid http", "http://p6-novel.byteimg.com/", true},
    }
    for _, tc := range cases {
        gotReferer, gotRefererOK = "", false
        if _, err := cache.download(context.Background(), srv.URL+"/cover.jpg", tc.referer); err != nil {
            t.Fatalf("%s: download err: %v", tc.name, err)
        }
        if gotRefererOK != tc.wantSet {
            t.Errorf("%s: referer set = %v, want %v (value=%q)", tc.name, gotRefererOK, tc.wantSet, gotReferer)
        }
        if tc.wantSet && gotReferer != tc.referer {
            t.Errorf("%s: referer = %q, want %q", tc.name, gotReferer, tc.referer)
        }
    }
}
