package main

import (
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"strings"
	"sync/atomic"
	"testing"
)

// A computation logs one line with its time in the engine's route, and nothing of the question.
func TestAComputationLogsItsStages(t *testing.T) {
	var logs bytes.Buffer
	engine, _ := scriptedEngine(t)
	res := askProposalsLogged(t, engine, computationDeadline, "bar", `["walk", "transit", "bike"]`, &logs)
	if res.StatusCode != http.StatusOK {
		t.Fatalf("status %d", res.StatusCode)
	}
	line := computationLine(t, logs.String())
	if line["route"] != "/v1/proposals" || line["outcome"] != "ok" || line["proposals_calls"] != 1.0 {
		t.Errorf("route, outcome and calls: %v", line)
	}
	for _, field := range []string{"_ms", "_wait_ms", "_decode_ms"} {
		if _, ok := line["proposals"+field].(float64); !ok {
			t.Errorf("no proposals%s in %v", field, line)
		}
	}
	if text := withoutTimes(logs.String()); strings.Contains(text, "43.60") || strings.Contains(text, "1.439") {
		t.Errorf("a position in the logs: %s", logs.String())
	}
}

// A failed attempt of a call is logged on the computation's line, its kind a fixed word, even when its retry succeeds.
func TestAComputationLogsItsFailedCalls(t *testing.T) {
	scripted, _ := scriptedEngine(t)
	var calls atomic.Int32
	engine := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		switch calls.Add(1) {
		case 1:
			http.Error(w, "busy", http.StatusServiceUnavailable)
		default:
			// The scripted engine's answer, relayed
			res, err := http.Post(scripted.base+r.URL.Path, "application/json", r.Body)
			if err != nil {
				t.Error(err)
				return
			}
			defer res.Body.Close()
			_, _ = io.Copy(w, res.Body)
		}
	})
	var logs bytes.Buffer
	res := askProposalsLogged(t, engine, computationDeadline, "bar", `["walk", "transit", "bike"]`, &logs)
	if res.StatusCode != http.StatusOK {
		t.Fatalf("status %d", res.StatusCode)
	}
	line := computationLine(t, logs.String())
	want := map[string]any{"outcome": "ok", "proposals_calls": 1.0, "proposals_failed": 1.0,
		"proposals_failures": "status_503"}
	for field, value := range want {
		if line[field] != value {
			t.Errorf("%s: %v, want %v", field, line[field], value)
		}
	}
}

// computationLine: the JSON log line "computation" among logs.
func computationLine(t *testing.T, logs string) map[string]any {
	t.Helper()
	var line map[string]any
	for _, text := range strings.Split(strings.TrimSpace(logs), "\n") {
		var entry map[string]any
		if err := json.Unmarshal([]byte(text), &entry); err != nil {
			t.Fatal(err)
		}
		if entry["msg"] == "computation" {
			line = entry
		}
	}
	if line == nil {
		t.Fatalf("no computation line in %s", logs)
	}
	return line
}

func TestMaxComputationsFromTheEnvironment(t *testing.T) {
	for text, want := range map[string]int{"": maxComputations, "1": 1, "1000": 1000, "10000": 10000} {
		if got, err := maxComputationsFrom(text); err != nil || got != want {
			t.Errorf("%q: %d, %v; want %d", text, got, err, want)
		}
	}
	for _, text := range []string{"0", "-3", "10001", "four", "4.5", " 4"} {
		if _, err := maxComputationsFrom(text); err == nil {
			t.Errorf("%q accepted", text)
		}
	}
}
