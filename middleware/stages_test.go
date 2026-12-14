package main

import (
	"bytes"
	"encoding/json"
	"net/http"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

// A computation logs one line with its time in each route of the engine, and nothing of the question.
func TestAComputationLogsItsStages(t *testing.T) {
	var logs bytes.Buffer
	res := askProposalsLogged(t, distanceEngine(t), computationDeadline, "bar", `["walk", "transit", "bike"]`, &logs)
	if res.StatusCode != http.StatusOK {
		t.Fatalf("status %d", res.StatusCode)
	}
	line := computationLine(t, logs.String())
	if line["route"] != "/v1/proposals" || line["outcome"] != "ok" {
		t.Errorf("route and outcome: %v", line)
	}
	for _, route := range []string{"times", "trips", "paths"} {
		if calls, _ := line[route+"_calls"].(float64); calls < 1 {
			t.Errorf("%s: %v calls", route, line[route+"_calls"])
		}
		for _, field := range []string{"_ms", "_wait_ms", "_decode_ms"} {
			if _, ok := line[route+field].(float64); !ok {
				t.Errorf("no %s%s in %v", route, field, line)
			}
		}
	}
	if strings.Contains(logs.String(), "43.60") || strings.Contains(logs.String(), "1.439") {
		t.Errorf("a position in the logs: %s", logs.String())
	}
}

// A failed attempt of a call is logged on the computation's line, its kind a fixed word, even when its retry succeeds.
func TestAComputationLogsItsFailedCalls(t *testing.T) {
	data, err := loadData(repoPlacesFile)
	if err != nil {
		t.Fatal(err)
	}
	answer := distanceEngineHandler(t, data, 1.2)
	var timesCalls, pathsCalls atomic.Int32
	engine := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		switch {
		case r.URL.Path == "/v1/times" && timesCalls.Add(1) == 1:
			http.Error(w, "busy", http.StatusServiceUnavailable)
		case r.URL.Path == "/v1/paths" && pathsCalls.Add(1) == 1:
			time.Sleep(400 * time.Millisecond) // answers after the call's timeout
		default:
			answer(w, r)
		}
	})
	engine.timeout = 200 * time.Millisecond
	var logs bytes.Buffer
	res := askProposalsLogged(t, engine, computationDeadline, "bar", `["walk", "transit", "bike"]`, &logs)
	if res.StatusCode != http.StatusOK {
		t.Fatalf("status %d", res.StatusCode)
	}
	line := computationLine(t, logs.String())
	want := map[string]any{"outcome": "ok", "times_calls": 1.0, "times_failed": 1.0, "times_failures": "status_503",
		"paths_calls": 1.0, "paths_failed": 1.0, "paths_failures": "timeout"}
	for field, value := range want {
		if line[field] != value {
			t.Errorf("%s: %v, want %v", field, line[field], value)
		}
	}
	if ms, _ := line["paths_failed_ms"].(float64); ms < 200 {
		t.Errorf("paths_failed_ms %v, under the call's timeout", line["paths_failed_ms"])
	}
	if _, ok := line["trips_failed"]; ok {
		t.Errorf("trips never failed: %v", line)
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
