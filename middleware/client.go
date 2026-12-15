package main

// A JSON client over HTTP, the engine's client's (it served MOTIS's too until 2026-12-13): a bound on the calls in flight, a timeout per call,
// one retry after a failure, a cap on the answer's size.

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"time"
)

// callRetryDelay: a failed call is tried once more after this.
const callRetryDelay = 2 * time.Second

type jsonClient struct {
	base       string
	http       *http.Client
	slots      chan struct{}
	retryDelay time.Duration
	timeout    time.Duration // one call
	maxAnswer  int           // an answer larger than this is refused
	failure    error         // wraps the server's failures (status, unreadable answer), for errors.Is
}

func newJSONClient(base string, parallel int, failure error, timeout time.Duration, maxAnswer int) jsonClient {
	transport := http.DefaultTransport.(*http.Transport).Clone()
	// One connection per call, closed after it (the request says "Connection: close"), rather than connections kept open
	// between calls: the engine's HTTP server (tiny_http 0.12) gives each open connection a thread of a pool that may
	// leave a new connection waiting while two arrive together; it waited behind connections kept open for ever (the
	// engine has no idle timeout), until the call's timeout: 18 calls of 10 s in a burst of 100 computations, load test of
	// 2026-12-14, reproduced locally, none in 5 bursts once closed. A connection on the same machine costs nothing measurable.
	transport.DisableKeepAlives = true
	return jsonClient{
		base:       base,
		http:       &http.Client{Transport: transport},
		slots:      make(chan struct{}, parallel),
		retryDelay: callRetryDelay,
		timeout:    timeout,
		maxAnswer:  maxAnswer,
		failure:    failure,
	}
}

// refusedError is a request the server refused (status 400), with its code: asked again, it would be refused again.
type refusedError struct{ code string }

func (e *refusedError) Error() string { return "refused: " + e.code }

// refusal is the code of a refused request, "" for any other error.
func refusal(err error) string {
	var refused *refusedError
	if errors.As(err, &refused) {
		return refused.code
	}
	return ""
}

// call sends one request (built anew for the retry) and decodes the JSON answer into out. It waits for a slot,
// gives up when ctx ends (the visitor left, or the computation's deadline), and tries once more after a failure
// (not after a refusal).
func (c *jsonClient) call(ctx context.Context, newRequest func(context.Context) (*http.Request, error), out any) error {
	err := c.callOnce(ctx, newRequest, out)
	if err == nil || ctx.Err() != nil || refusal(err) != "" {
		return err
	}
	select {
	case <-time.After(c.retryDelay):
	case <-ctx.Done():
		return ctx.Err()
	}
	return c.callOnce(ctx, newRequest, out)
}

func (c *jsonClient) callOnce(ctx context.Context, newRequest func(context.Context) (*http.Request, error), out any) error {
	start := time.Now()
	select {
	case c.slots <- struct{}{}:
	case <-ctx.Done():
		return ctx.Err()
	}
	defer func() { <-c.slots }()
	waited := time.Since(start)

	callCtx, cancel := context.WithTimeout(ctx, c.timeout)
	defer cancel()
	req, err := newRequest(callCtx)
	if err != nil {
		return err
	}
	sent := time.Now()
	// fail records a failed attempt (its kind, a fixed word, and how long it took) and wraps its cause.
	fail := func(kind string, cause any) error {
		switch {
		case ctx.Err() != nil:
			kind = "cancelled" // the visitor left, or the computation's deadline passed
		case callCtx.Err() != nil:
			kind = "timeout"
		}
		recordFailure(ctx, req.URL.Path, kind, time.Since(sent))
		return fmt.Errorf("%w: %v", c.failure, cause)
	}
	res, err := c.http.Do(req)
	if err != nil {
		return fail("network", err)
	}
	defer res.Body.Close()
	body, err := io.ReadAll(io.LimitReader(res.Body, int64(c.maxAnswer)+1))
	if err != nil {
		return fail("network", err)
	}
	if len(body) > c.maxAnswer {
		return fail("too_large", "answer too large")
	}
	if res.StatusCode == http.StatusBadRequest {
		var refusal struct {
			Error string `json:"error"`
		}
		_ = json.Unmarshal(body, &refusal)
		return fmt.Errorf("%w (%w)", fail("status_400", "status 400"), &refusedError{code: refusal.Error})
	}
	if res.StatusCode != http.StatusOK {
		return fail(fmt.Sprintf("status_%d", res.StatusCode), fmt.Sprintf("status %d", res.StatusCode))
	}
	received := time.Now()
	if err := json.Unmarshal(body, out); err != nil {
		return fail("decode", err)
	}
	recordCall(ctx, req.URL.Path, waited, received.Sub(sent), time.Since(received))
	return nil
}

func (c *jsonClient) get(path string) func(context.Context) (*http.Request, error) {
	return func(ctx context.Context) (*http.Request, error) {
		return http.NewRequestWithContext(ctx, http.MethodGet, c.base+path, nil)
	}
}

func (c *jsonClient) postJSON(path string, payload any) func(context.Context) (*http.Request, error) {
	return func(ctx context.Context) (*http.Request, error) {
		body, err := json.Marshal(payload)
		if err != nil {
			return nil, err
		}
		req, err := http.NewRequestWithContext(ctx, http.MethodPost, c.base+path, bytes.NewReader(body))
		if err == nil {
			req.Header.Set("Content-Type", "application/json")
		}
		return req, err
	}
}
