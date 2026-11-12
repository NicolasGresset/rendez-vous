package main

import (
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"
)

func TestBenchmarkAddress(t *testing.T) {
	for n, want := range map[int64]string{0: "198.18.0.0", 257: "198.18.1.1", 1 << 16: "198.19.0.0", 1<<17 + 2: "198.18.0.2"} {
		if got := benchmarkAddress(n); got != want {
			t.Errorf("benchmarkAddress(%d) = %s, want %s", n, got, want)
		}
	}
}

func TestPercentile(t *testing.T) {
	sorted := []float64{1, 2, 3, 4, 5, 6, 7, 8, 9, 10}
	if got := percentile(sorted, 0.5); got != 5 {
		t.Errorf("p50 = %v, want 5", got)
	}
	if got := percentile(sorted, 0.95); got != 10 {
		t.Errorf("p95 = %v, want 10", got)
	}
	if got := percentile([]float64{3}, 0.5); got != 3 {
		t.Errorf("p50 of one = %v, want 3", got)
	}
}

func TestSummarize(t *testing.T) {
	s := summarize("c2", []Result{
		{Status: 200, Seconds: 1, PlaceType: "bar"}, {Status: 200, Seconds: 3, PlaceType: "bar"},
		{Status: 503, Error: "busy", Seconds: 5}, {Error: "no_answer"},
	}, 30)
	if s.Count != 4 || s.OK != 2 || s.OKPerMinute != 4 || s.Max != 3 || s.MeanOK["bar"] != 2 {
		t.Errorf("summary %+v", s)
	}
	if s.Codes["200"] != 2 || s.Codes["503 busy"] != 1 || s.Codes["0 no_answer"] != 1 {
		t.Errorf("codes %v", s.Codes)
	}
}

func TestSteps(t *testing.T) {
	if steps, err := parseSteps("1, 4,8"); err != nil || len(steps) != 3 || steps[1] != 4 {
		t.Errorf("parseSteps = %v, %v", steps, err)
	}
	for _, bad := range []string{"", "0", "2,x"} {
		if _, err := parseSteps(bad); err == nil {
			t.Errorf("parseSteps(%q) accepted", bad)
		}
	}
}

// Every request carries its question in turn, a client address of its own and the JSON content type; the spike's
// requests are all in flight at once.
func TestRequests(t *testing.T) {
	var mu sync.Mutex
	clients := map[string]bool{}
	var bodies []string
	inFlight, most := 0, 0
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		mu.Lock()
		clients[r.Header.Get("X-Forwarded-For")] = true
		bodies = append(bodies, string(body))
		inFlight++
		most = max(most, inFlight)
		mu.Unlock()
		time.Sleep(50 * time.Millisecond)
		mu.Lock()
		inFlight--
		mu.Unlock()
		if r.Header.Get("Content-Type") != "application/json" {
			w.WriteHeader(http.StatusUnsupportedMediaType)
			return
		}
		if strings.Contains(string(body), "cafe") {
			w.WriteHeader(http.StatusServiceUnavailable)
			_, _ = w.Write([]byte(`{"error":"busy","retryAfter":10}`))
			return
		}
		_, _ = w.Write([]byte(`{"places":[]}`))
	}))
	defer server.Close()

	var out strings.Builder
	tester := &tester{url: server.URL, began: time.Now(), client: server.Client(), out: json.NewEncoder(&out),
		questions: []json.RawMessage{json.RawMessage(`{"placeType":"bar"}`), json.RawMessage(`{"placeType":"cafe"}`)}}
	results := tester.spike("spike6", 6)
	if most != 6 || len(clients) != 6 {
		t.Errorf("at most %d in flight, %d clients; want 6 and 6", most, len(clients))
	}
	s := summarize("spike6", results, 1)
	if s.Codes["200"] != 3 || s.Codes["503 busy"] != 3 || s.MeanOK["bar"] == 0 {
		t.Errorf("codes %v, means %v", s.Codes, s.MeanOK)
	}
	if lines := strings.Count(out.String(), "\n"); lines != 6 {
		t.Errorf("%d lines written, want 6", lines)
	}
	looped := tester.closedLoop("c2", 2, 120*time.Millisecond)
	if len(looped) < 4 || len(looped) > 8 {
		t.Errorf("2 workers for 120 ms of 50 ms requests: %d requests", len(looped))
	}
}
