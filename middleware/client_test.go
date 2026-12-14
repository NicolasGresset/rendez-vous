package main

import (
	"context"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

// ping is one call of the client, its answer read and thrown away.
func ping(ctx context.Context, client *EngineClient) error {
	var answer struct{}
	return client.call(ctx, client.postJSON("/v1/proposals", map[string]int{"n": 1}), &answer)
}

func TestAFailedCallIsTriedOnceMore(t *testing.T) {
	var calls atomic.Int32
	client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		if calls.Add(1) == 1 {
			http.Error(w, "busy", http.StatusServiceUnavailable)
			return
		}
		io.WriteString(w, `{"paths": [null]}`)
	})
	if err := ping(context.Background(), client); err != nil {
		t.Errorf("err %v", err)
	}
	if calls.Load() != 2 {
		t.Errorf("%d calls", calls.Load())
	}
}

func TestTwoFailuresAreAnError(t *testing.T) {
	var calls atomic.Int32
	client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		http.Error(w, "broken", http.StatusInternalServerError)
	})
	err := ping(context.Background(), client)
	if !errors.Is(err, errEngine) || calls.Load() != 2 {
		t.Errorf("err %v, %d calls", err, calls.Load())
	}
}

func TestACancelledComputationStopsItsCalls(t *testing.T) {
	var calls atomic.Int32
	release := make(chan struct{})
	client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		select { // a slow engine
		case <-release:
		case <-r.Context().Done():
		}
	})
	defer close(release)
	ctx, cancel := context.WithCancel(context.Background())
	go func() { time.Sleep(50 * time.Millisecond); cancel() }()
	err := ping(ctx, client)
	if !errors.Is(err, context.Canceled) && !errors.Is(err, errEngine) {
		t.Errorf("err %v", err)
	}
	if ctx.Err() == nil || calls.Load() != 1 {
		t.Errorf("%d calls: no retry once cancelled", calls.Load())
	}
}

func TestCallsInFlightAreBounded(t *testing.T) {
	const parallel = 3
	var inFlight, most atomic.Int32
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		n := inFlight.Add(1)
		for {
			m := most.Load()
			if n <= m || most.CompareAndSwap(m, n) {
				break
			}
		}
		time.Sleep(20 * time.Millisecond)
		inFlight.Add(-1)
		io.WriteString(w, `{"paths": [null]}`)
	}))
	t.Cleanup(server.Close)
	client := NewEngineClient(server.URL, parallel)
	var wg sync.WaitGroup
	for i := 0; i < 12; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			if err := ping(context.Background(), client); err != nil {
				t.Error(err)
			}
		}()
	}
	wg.Wait()
	if most.Load() != parallel {
		t.Errorf("at most %d calls at once, want %d", most.Load(), parallel)
	}
}

func TestEachCallClosesItsConnection(t *testing.T) {
	// The engine's HTTP server may leave a new connection waiting behind those kept open (client.go): none is kept.
	var kept atomic.Int32
	client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		if !r.Close {
			kept.Add(1)
		}
		io.WriteString(w, `{"paths": [null]}`)
	})
	for range 3 {
		if err := ping(context.Background(), client); err != nil {
			t.Fatal(err)
		}
	}
	if kept.Load() != 0 {
		t.Errorf("%d calls kept their connection open", kept.Load())
	}
}
