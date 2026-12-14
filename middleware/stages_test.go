package main

import (
	"bytes"
	"encoding/json"
	"net/http"
	"strings"
	"testing"
)

// A computation logs one line with its time in each route of the engine, and nothing of the question.
func TestAComputationLogsItsStages(t *testing.T) {
	var logs bytes.Buffer
	res := askProposalsLogged(t, distanceEngine(t), computationDeadline, "bar", `["walk", "transit", "bike"]`, &logs)
	if res.StatusCode != http.StatusOK {
		t.Fatalf("status %d", res.StatusCode)
	}
	var line map[string]any
	for _, text := range strings.Split(strings.TrimSpace(logs.String()), "\n") {
		var entry map[string]any
		if err := json.Unmarshal([]byte(text), &entry); err != nil {
			t.Fatal(err)
		}
		if entry["msg"] == "computation" {
			line = entry
		}
	}
	if line == nil {
		t.Fatalf("no computation line in %s", logs.String())
	}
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
