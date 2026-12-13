package main

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

// fakeMotis answers every call with handle; the client points at it, without retry delay.
func fakeMotis(t *testing.T, parallel int, handle http.HandlerFunc) *MotisClient {
	t.Helper()
	server := httptest.NewServer(handle)
	t.Cleanup(server.Close)
	client := NewMotisClient(server.URL, parallel)
	client.retryDelay = 0
	return client
}

var (
	capitole   = Point{43.6045, 1.4442}
	ramonville = Point{43.5557, 1.4746}
)

func TestStreetDurationsAsksAsThePage(t *testing.T) {
	var got map[string]any
	client := fakeMotis(t, 1, func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost || r.URL.Path != "/api/v1/one-to-many" {
			t.Errorf("%s %s", r.Method, r.URL.Path)
		}
		_ = json.NewDecoder(r.Body).Decode(&got)
		io.WriteString(w, `[{"duration": 1260}, {}]`)
	})
	durations, err := client.StreetDurations(context.Background(), ModeBike, capitole, []Point{ramonville, capitole})
	if err != nil {
		t.Fatal(err)
	}
	if durations[0] != 1260 || durations[1] != Unreachable {
		t.Errorf("durations %v", durations)
	}
	// The body of js/motis.js streetDurations
	want := `{"arriveBy":false,"many":["43.5557;1.4746","43.6045;1.4442"],"max":14400,"maxMatchingDistance":250,"mode":"BIKE","one":"43.6045;1.4442"}`
	if b, _ := json.Marshal(got); string(b) != want {
		t.Errorf("body %s\nwant %s", b, want)
	}
}

func TestStreetPathAsksAsThePage(t *testing.T) {
	var query map[string][]string
	client := fakeMotis(t, 1, func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet || r.URL.Path != "/api/v6/plan" {
			t.Errorf("%s %s", r.Method, r.URL.Path)
		}
		query = r.URL.Query()
		io.WriteString(w, `{"direct": [{"startTime": "2026-11-03T17:41:00Z", "endTime": "2026-11-03T18:03:00Z", "legs": [
			{"mode": "BIKE", "startTime": "2026-11-03T17:41:00Z", "endTime": "2026-11-03T18:03:00Z",
			 "from": {"name": "START"}, "to": {"name": "END"},
			 "legGeometry": {"points": "_p~iF~ps|U_ulLnnqC", "precision": 7}}]}]}`)
	})
	legs, err := client.StreetPath(context.Background(), ModeBike, capitole, ramonville)
	if err != nil || len(legs) != 1 {
		t.Fatalf("legs %v, err %v", legs, err)
	}
	for name, want := range map[string]string{
		"fromPlace": "43.6045,1.4442", "toPlace": "43.5557,1.4746", "directModes": "BIKE", "maxDirectTime": "14400",
	} {
		if got := query[name]; len(got) != 1 || got[0] != want {
			t.Errorf("%s = %v, want %s", name, got, want)
		}
	}
	leg := legs[0]
	if leg.Mode != "BIKE" || leg.Path == nil || leg.Path.Points != "_p~iF~ps|U_ulLnnqC" || leg.Path.Precision != 7 ||
		leg.To != "END" || leg.Arrival.Sub(leg.Departure) != 22*time.Minute {
		t.Errorf("leg %+v", leg)
	}
}

func TestStreetPathNotFound(t *testing.T) {
	client := fakeMotis(t, 1, func(w http.ResponseWriter, r *http.Request) {
		io.WriteString(w, `{"direct": []}`)
	})
	if legs, err := client.StreetPath(context.Background(), ModeWalk, capitole, ramonville); err != nil || legs != nil {
		t.Errorf("legs %v, err %v", legs, err)
	}
}

func TestAFailedCallIsTriedOnceMore(t *testing.T) {
	var calls atomic.Int32
	client := fakeMotis(t, 1, func(w http.ResponseWriter, r *http.Request) {
		if calls.Add(1) == 1 {
			http.Error(w, "busy", http.StatusServiceUnavailable)
			return
		}
		io.WriteString(w, `[{"duration": 60}]`)
	})
	if d, err := client.StreetDurations(context.Background(), ModeWalk, capitole, []Point{ramonville}); err != nil || d[0] != 60 {
		t.Errorf("durations %v, err %v", d, err)
	}
	if calls.Load() != 2 {
		t.Errorf("%d calls", calls.Load())
	}
}

func TestTwoFailuresAreAnError(t *testing.T) {
	var calls atomic.Int32
	client := fakeMotis(t, 1, func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		http.Error(w, "broken", http.StatusInternalServerError)
	})
	_, err := client.StreetDurations(context.Background(), ModeWalk, capitole, []Point{ramonville})
	if !errors.Is(err, errMotis) || calls.Load() != 2 {
		t.Errorf("err %v, %d calls", err, calls.Load())
	}
}

func TestAnAnswerOfTheWrongSizeIsNotBelieved(t *testing.T) {
	var calls atomic.Int32
	client := fakeMotis(t, 1, func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		io.WriteString(w, `[{"duration": 60}, {"duration": 70}]`) // two durations for one point
	})
	_, err := client.StreetDurations(context.Background(), ModeWalk, capitole, []Point{ramonville})
	// Not tried again: the same question would get the same answer
	if !errors.Is(err, errMotis) || calls.Load() != 1 {
		t.Errorf("err %v, %d calls", err, calls.Load())
	}
}

func TestACancelledComputationStopsItsCalls(t *testing.T) {
	var calls atomic.Int32
	release := make(chan struct{})
	client := fakeMotis(t, 1, func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		select { // a slow MOTIS
		case <-release:
		case <-r.Context().Done():
		}
	})
	defer close(release)
	ctx, cancel := context.WithCancel(context.Background())
	go func() { time.Sleep(50 * time.Millisecond); cancel() }()
	_, err := client.StreetDurations(ctx, ModeWalk, capitole, []Point{ramonville})
	if !errors.Is(err, context.Canceled) && !errors.Is(err, errMotis) {
		t.Errorf("err %v", err)
	}
	if ctx.Err() == nil || calls.Load() != 1 {
		t.Errorf("%d calls: no retry once cancelled", calls.Load())
	}
}

func TestCallsInFlightAreBounded(t *testing.T) {
	const parallel = 3
	var inFlight, most atomic.Int32
	client := fakeMotis(t, parallel, func(w http.ResponseWriter, r *http.Request) {
		n := inFlight.Add(1)
		for {
			m := most.Load()
			if n <= m || most.CompareAndSwap(m, n) {
				break
			}
		}
		time.Sleep(20 * time.Millisecond)
		inFlight.Add(-1)
		io.WriteString(w, `[{"duration": 60}]`)
	})
	var wg sync.WaitGroup
	for i := 0; i < 12; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			if _, err := client.StreetDurations(context.Background(), ModeWalk, capitole, []Point{ramonville}); err != nil {
				t.Error(err)
			}
		}()
	}
	wg.Wait()
	if most.Load() != parallel {
		t.Errorf("at most %d calls at once, want %d", most.Load(), parallel)
	}
}
