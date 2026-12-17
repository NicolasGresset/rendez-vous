//go:build integration

package main

// Against the real engine (not in CI): what an answer weighs, raw and compressed, and how long the engine takes
// (docs/architecture.md § API contract). go test -tags integration -run IntegrationAnswer -v ./...

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/json"
	"os"
	"testing"
	"time"
)

func TestIntegrationAnswerSizeAndTime(t *testing.T) {
	engineURL := os.Getenv("ENGINE_URL")
	if engineURL == "" {
		engineURL = "http://localhost:8091"
	}
	engine := NewEngineClient(engineURL, maxComputations)
	info, err := engine.City(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if places, err := engine.PlacesFile(context.Background()); err != nil || places.version != info.Places {
		t.Fatalf("places file: %v", err)
	}
	day := time.Now().In(info.location)
	for day.Weekday() != time.Tuesday || !day.After(time.Now()) {
		day = day.AddDate(0, 0, 1)
	}
	meeting := time.Date(day.Year(), day.Month(), day.Day(), 19, 0, 0, 0, info.location)
	groups := map[string][]struct{ Lat, Lon float64 }{
		"T1": {{43.60331, 1.43941}, {43.6005, 1.4760}, {43.59499, 1.43368}},
		"Q3": {{43.66843, 1.42896}, {43.58264, 1.34517}, {43.51703, 1.498}, {43.58534, 1.53031}},
	}
	configs := map[string]func(i int) []Mode{
		"transit": func(int) []Mode { return []Mode{ModeWalk, ModeTransit} },
		"mixed": func(i int) []Mode {
			return [][]Mode{{ModeCar}, {ModeBike}, {ModeWalk, ModeTransit}, {ModeWalk, ModeTransit}}[i]
		},
	}
	for _, kind := range []PlaceType{"bar", "restaurant", "station"} {
		for g, points := range groups {
			for name, modes := range configs {
				q := Question{MeetingTime: meeting, PlaceType: kind}
				for i, p := range points {
					q.Participants = append(q.Participants, Participant{Lat: p.Lat, Lon: p.Lon, Modes: modes(i), People: 1})
				}
				start := time.Now()
				answer, err := engine.Proposals(context.Background(), q)
				if err != nil {
					t.Fatal(err)
				}
				computed := time.Since(start)
				raw, _ := json.Marshal(answer)
				var compressed bytes.Buffer
				zw, _ := gzip.NewWriterLevel(&compressed, gzip.DefaultCompression)
				zw.Write(raw)
				zw.Close()
				t.Logf("%-10s %s %-7s: %2d places in %4dms; answer %3d KB, gzip %2d KB",
					kind, g, name, len(answer.Places), computed.Milliseconds(), len(raw)/1024, compressed.Len()/1024)
			}
		}
	}
}
