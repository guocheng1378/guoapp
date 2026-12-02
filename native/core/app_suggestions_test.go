package core

import (
	"net/http"
	"testing"
)

type suggestionTransport func(*http.Request) (*http.Response, error)

func (transport suggestionTransport) RoundTrip(request *http.Request) (*http.Response, error) {
	return transport(request)
}


func TestNativeSuggestionsAcceptRootAndEmptyResults(t *testing.T) {
	for _, body := range []string{`{"suggest_list":[]}`, `{"data":{"suggest_list":null}}`} {
		items, err := nativeParseSuggestions([]byte(body))
		if err != nil || len(items) != 0 {
			t.Fatalf("empty results rejected: %v", err)
		}
	}
	items, err := nativeParseSuggestions([]byte(`{"suggest_list":[{"name":"重生"}]}`))
	if err != nil || len(items) != 1 || items[0] != "重生" {
		t.Fatalf("root result: %v %v", items, err)
	}
	if _, err := nativeParseSuggestions([]byte("<html>error</html>")); err == nil {
		t.Fatal("HTML accepted")
	}
}
