package main

// The time a computation spends in each of its calls to the engine, logged once it ends (docs/architecture.md § Load
// test): to see where the time goes, without any position nor anything else of the question.

import (
	"context"
	"log/slog"
	"sort"
	"strings"
	"sync"
	"time"
)

// callStats: a computation's calls to one route of the engine, durations summed over the calls.
type callStats struct {
	calls  int
	wait   time.Duration // waiting for one of the client's slots
	http   time.Duration // the request sent and the answer read: the engine's work and the network
	decode time.Duration // the answer's JSON decoded

	failed     int           // attempts that failed (each retried once, or the computation failed)
	failedTime time.Duration // the time the failed attempts took, from the request sent to the failure
	failures   []string      // their kinds, in order: timeout, network, status_503, too_large, decode, cancelled
}

// stages collects the calls of one computation; the calls may run at once.
type stages struct {
	mu     sync.Mutex
	byPath map[string]*callStats
}

type stagesKey struct{}

// withStages returns a context whose engine calls are recorded in the returned stages.
func withStages(ctx context.Context) (context.Context, *stages) {
	s := &stages{byPath: map[string]*callStats{}}
	return context.WithValue(ctx, stagesKey{}, s), s
}

// recordCall adds a call to the context's stages, if it has any. path: the engine's route, such as /v1/proposals.
func recordCall(ctx context.Context, path string, wait, http, decode time.Duration) {
	s, ok := ctx.Value(stagesKey{}).(*stages)
	if !ok {
		return
	}
	name := strings.TrimPrefix(path, "/v1/")
	s.mu.Lock()
	defer s.mu.Unlock()
	c := s.byPath[name]
	if c == nil {
		c = &callStats{}
		s.byPath[name] = c
	}
	c.calls++
	c.wait += wait
	c.http += http
	c.decode += decode
}

// recordFailure adds a failed attempt of a call to the context's stages, if it has any. kind: a fixed word, never
// text from the answer.
func recordFailure(ctx context.Context, path, kind string, took time.Duration) {
	s, ok := ctx.Value(stagesKey{}).(*stages)
	if !ok {
		return
	}
	name := strings.TrimPrefix(path, "/v1/")
	s.mu.Lock()
	defer s.mu.Unlock()
	c := s.byPath[name]
	if c == nil {
		c = &callStats{}
		s.byPath[name] = c
	}
	c.failed++
	c.failedTime += took
	c.failures = append(c.failures, kind)
}

// attrs: for each route called, in alphabetical order, <route>_calls, <route>_ms (the requests), <route>_wait_ms and
// <route>_decode_ms, in milliseconds with a decimal (the calls that succeeded); after a failed attempt,
// <route>_failed, <route>_failed_ms and <route>_failures (their kinds, separated by commas).
func (s *stages) attrs() []any {
	s.mu.Lock()
	defer s.mu.Unlock()
	names := make([]string, 0, len(s.byPath))
	for name := range s.byPath {
		names = append(names, name)
	}
	sort.Strings(names)
	var attrs []any
	for _, name := range names {
		c := s.byPath[name]
		attrs = append(attrs, slog.Int(name+"_calls", c.calls), slog.Float64(name+"_ms", milliseconds(c.http)),
			slog.Float64(name+"_wait_ms", milliseconds(c.wait)), slog.Float64(name+"_decode_ms", milliseconds(c.decode)))
		if c.failed > 0 {
			attrs = append(attrs, slog.Int(name+"_failed", c.failed),
				slog.Float64(name+"_failed_ms", milliseconds(c.failedTime)),
				slog.String(name+"_failures", strings.Join(c.failures, ",")))
		}
	}
	return attrs
}

// milliseconds, to a tenth
func milliseconds(d time.Duration) float64 {
	return float64(d.Microseconds()/100) / 10
}
