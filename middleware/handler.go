package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"log/slog"
	"net/http"
	"strconv"
	"strings"
	"time"
)

// corsMaxAge is how long a browser may reuse a preflight answer (browsers cap it: 2 h in Chrome, 24 h in Firefox)
const corsMaxAge = "7200"

// knownPaths are the routes without a city, logged by name (routeName). /v1/proposals and /v1/place are those of the pages
// opened before 2026-12-15: to remove once none is left.
var knownPaths = map[string]bool{"/v1/health": true, "/v1/cities": true, "/v1/feedback": true,
	"/v1/proposals": true, "/v1/place": true}

// cityRoutes are the routes of a city, after /v1/<city>/.
var cityRoutes = map[string]bool{"proposals": true, "place": true, "places": true}

// computationDeadline bounds a whole computation, from the visitor's request to the answer (under the server's 30 s
// write timeout); each call to the engine has its own, shorter, timeout.
const computationDeadline = 25 * time.Second

// placesFileDeadline bounds the sending of a places file (~0.5 to 1 MB compressed).
const placesFileDeadline = 2 * time.Minute

// service is what the routes need: the cities and their engines, the limits (the same for every city: one machine), and
// the deadline of a computation (shorter in tests).
type service struct {
	cities   []*City // at least one; the first one's are the routes without a city
	deadline time.Duration
	logger   *slog.Logger
	limits   *rateLimiter  // per client, computations
	places   *rateLimiter  // per client, single places
	files    *rateLimiter  // per client, places files
	slots    chan struct{} // the computations running, maxComputations at most
	wait     time.Duration // how long a request waits for a slot
	// The visitors' feedback: nil when FEEDBACK_DIR cannot be written (the route then answers it is unavailable)
	feedback       *feedbackStore
	feedbackLimits *rateLimiter // per client
}

func newService(cities []*City, logger *slog.Logger) *service {
	return &service{cities: cities, deadline: computationDeadline, logger: logger,
		limits: newRateLimiter(perMinute, time.Minute, perDay), places: newRateLimiter(placesPerMinute, time.Minute, placesPerDay),
		files: newRateLimiter(filesPerMinute, time.Minute, filesPerDay),
		slots: make(chan struct{}, maxComputations), wait: computationWait,
		feedbackLimits: newRateLimiter(feedbackPerHour, time.Hour, feedbackPerDay)}
}

// city is the city of an id, nil when it is not served.
func (svc *service) city(id string) *City {
	for _, c := range svc.cities {
		if c.ID == id {
			return c
		}
	}
	return nil
}

// cityOf is the city a request is about, from its path, or nil once the request is refused.
func (svc *service) cityOf(w http.ResponseWriter, r *http.Request) *City {
	id := r.PathValue("city")
	if id == "" {
		return svc.cities[0] // the routes of the pages opened before the cities
	}
	city := svc.city(id)
	if city == nil {
		writeError(w, http.StatusNotFound, "unknown_city")
	}
	return city
}

// routeName is a path as the logs give it: a route of ours, of a city served if it is a city's, else "other", so that no
// string chosen by the client reaches the logs.
func (svc *service) routeName(path string) string {
	if knownPaths[path] {
		return path
	}
	if parts := strings.Split(path, "/"); svc != nil && len(parts) == 4 && parts[0] == "" && parts[1] == "v1" &&
		svc.city(parts[2]) != nil && cityRoutes[parts[3]] {
		return path
	}
	return "other"
}

// newHandler builds the whole chain: request log, then CORS, then the routes.
func newHandler(origins map[string]bool, logger *slog.Logger, svc *service) http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("/v1/health", handleHealth)
	mux.HandleFunc("/v1/cities", svc.handleCities)
	// {city} is any one part of the path, given by r.PathValue("city")
	mux.HandleFunc("/v1/{city}/proposals", svc.handleProposals)
	mux.HandleFunc("/v1/{city}/place", svc.handlePlace)
	mux.HandleFunc("/v1/{city}/places", svc.handlePlacesFile)
	mux.HandleFunc("/v1/proposals", svc.handleProposals)
	mux.HandleFunc("/v1/place", svc.handlePlace)
	mux.HandleFunc("/v1/feedback", svc.handleFeedback)
	mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		writeError(w, http.StatusNotFound, "not_found")
	})
	return logRequests(logger, svc.routeName, withCORS(origins, mux))
}

// handleHealth answers that the middleware runs. The page calls it as soon as the form is in use, which also opens
// the connection that the computation will reuse.
func handleHealth(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		writeError(w, http.StatusMethodNotAllowed, "method_not_allowed")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, http.StatusOK, map[string]string{"status": "ok"})
}

// handleCities answers the cities served, in the order of ENGINES, with what the page needs of each. A city whose engine
// never answered is left out, its name being unknown; one whose engine no longer answers is said not available.
func (svc *service) handleCities(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		writeError(w, http.StatusMethodNotAllowed, "method_not_allowed")
		return
	}
	// CityInfo's fields are written beside available: that is what embedding a type without a name does
	type servedCity struct {
		*CityInfo
		Available bool `json:"available"`
	}
	cities := []servedCity{}
	for _, c := range svc.cities {
		if info := c.info.Load(); info != nil {
			cities = append(cities, servedCity{info, c.available.Load()})
		}
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, http.StatusOK, map[string]any{"cities": cities})
}

// handlePlacesFile gives a city's places file, for the page's address search, from memory: the engine is not asked. The
// browser keeps it and asks each time whether it changed (its version is the ETag): an answer without a body, 304, when not.
func (svc *service) handlePlacesFile(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		writeError(w, http.StatusMethodNotAllowed, "method_not_allowed")
		return
	}
	city := svc.cityOf(w, r)
	if city == nil {
		return
	}
	places := city.places.Load()
	if places == nil {
		writeError(w, http.StatusServiceUnavailable, "engine_unavailable")
		return
	}
	if ok, wait := svc.files.allow(clientKey(r), time.Now()); !ok {
		writeRetry(w, http.StatusTooManyRequests, "rate_limited", retryAfter(wait))
		return
	}
	// Longer than the server's write timeout: a phone with a poor network may need more than 30 s
	_ = http.NewResponseController(w).SetWriteDeadline(time.Now().Add(placesFileDeadline))
	h := w.Header()
	h.Set("Content-Type", "application/json")
	h.Set("Content-Encoding", "gzip") // every browser takes it: no other version is kept
	h.Set("X-Content-Type-Options", "nosniff")
	h.Set("Cache-Control", "no-cache") // kept, but checked each time
	h.Set("ETag", `"`+places.version+`"`)
	http.ServeContent(w, r, "", time.Time{}, bytes.NewReader(places.gzipped))
}

// cityToCompute is the city of a computation and what its engine said of it, or nil once the request is refused.
func (svc *service) cityToCompute(w http.ResponseWriter, r *http.Request) (*City, *CityInfo) {
	if r.Method != http.MethodPost {
		writeError(w, http.StatusMethodNotAllowed, "method_not_allowed")
		return nil, nil
	}
	city := svc.cityOf(w, r)
	if city == nil {
		return nil, nil
	}
	info := city.info.Load()
	if info == nil {
		writeError(w, http.StatusServiceUnavailable, "engine_unavailable")
		return nil, nil
	}
	return city, info
}

// handleProposals validates the question and answers the engine's proposals.
func (svc *service) handleProposals(w http.ResponseWriter, r *http.Request) {
	city, info := svc.cityToCompute(w, r)
	if city == nil {
		return
	}
	q, refusal := readQuestion(w, r, info, time.Now())
	if refusal != nil {
		writeRequestError(w, refusal)
		return
	}
	svc.run(w, r, svc.limits, func(ctx context.Context) (any, error) { return city.engine.Proposals(ctx, q) })
}

// handlePlace computes the trips to one other place of a kept zone, chosen in the page (the proposals give at most
// 5 places of a zone with their trips): the same question, the place's id, the same limits but its own quotas. The
// engine checks the place (a candidate of a zone of the type asked); a place it refuses is not counted.
func (svc *service) handlePlace(w http.ResponseWriter, r *http.Request) {
	city, info := svc.cityToCompute(w, r)
	if city == nil {
		return
	}
	q, place, refusal := readPlaceQuestion(w, r, info, time.Now())
	if refusal != nil {
		writeRequestError(w, refusal)
		return
	}
	svc.run(w, r, svc.places, func(ctx context.Context) (any, error) { return city.engine.Place(ctx, q, place) })
}

// run applies the limits, then computes within the deadline and answers. Per client: refused before any work, with
// the wait; counted only once the computation runs. For the service: a place among the computations running, waited
// for a few seconds. The engine failing (after its retry) is a 503, the deadline passed a 504; a visitor who left gets
// nothing (the calls stopped). A place the engine refuses is a 400 and not counted.
func (svc *service) run(w http.ResponseWriter, r *http.Request, limits *rateLimiter, compute func(context.Context) (any, error)) {
	key := clientKey(r)
	if ok, wait := limits.allow(key, time.Now()); !ok {
		writeRetry(w, http.StatusTooManyRequests, "rate_limited", retryAfter(wait))
		return
	}
	queued := time.Now()
	select {
	case svc.slots <- struct{}{}:
		defer func() { <-svc.slots }()
	case <-time.After(svc.wait):
		limits.undo(key)
		writeRetry(w, http.StatusServiceUnavailable, "busy", busyRetrySeconds)
		return
	case <-r.Context().Done():
		limits.undo(key)
		return
	}

	started := time.Now()
	ctx, cancel := context.WithTimeout(r.Context(), svc.deadline)
	defer cancel()
	ctx, stages := withStages(ctx)
	answer, err := compute(ctx)
	outcome := "ok"
	invalidPlace := refusal(err) == "invalid_place"
	switch {
	case err == nil:
	case r.Context().Err() != nil:
		outcome = "left"
	case errors.Is(ctx.Err(), context.DeadlineExceeded):
		outcome = "timeout"
	case invalidPlace:
		outcome = "refused"
	default:
		outcome = "error"
	}
	// Where the time went: waiting for a place among the computations, then the computation and its calls
	svc.logger.Info("computation", append([]any{"route", svc.routeName(r.URL.Path), "outcome", outcome,
		"queue_ms", milliseconds(started.Sub(queued)), "ms", milliseconds(time.Since(started))}, stages.attrs()...)...)
	switch {
	case err == nil:
		w.Header().Set("Cache-Control", "no-store")
		writeJSON(w, http.StatusOK, answer)
	case r.Context().Err() != nil:
		// The visitor left: nobody to answer
	case errors.Is(ctx.Err(), context.DeadlineExceeded): // the computation's own deadline, whatever the call that hit it
		writeError(w, http.StatusGatewayTimeout, "timeout")
	case invalidPlace:
		limits.undo(key)
		writeError(w, http.StatusBadRequest, "invalid_place")
	default:
		svc.logger.Error("computation", "error", err.Error())
		writeError(w, http.StatusServiceUnavailable, "engine_unavailable")
	}
}

// withCORS lets the allowed origins read the answers, answers their preflight requests, and refuses any request
// carrying another origin. Browsers enforce CORS on their side; refusing here too means a page of another site
// gets no work done by the server, even with a request that browsers send without a preflight.
// Requests without an Origin header (curl, Docker's health check) are not concerned.
func withCORS(origins map[string]bool, next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		h := w.Header()
		h.Add("Vary", "Origin")
		origin := r.Header.Get("Origin")
		if origin == "" {
			next.ServeHTTP(w, r)
			return
		}
		if !origins[origin] {
			writeError(w, http.StatusForbidden, "origin_not_allowed")
			return
		}
		h.Set("Access-Control-Allow-Origin", origin)
		if r.Method == http.MethodOptions && r.Header.Get("Access-Control-Request-Method") != "" {
			h.Set("Access-Control-Allow-Methods", "GET, POST")
			h.Set("Access-Control-Allow-Headers", "Content-Type")
			h.Set("Access-Control-Max-Age", corsMaxAge)
			w.WriteHeader(http.StatusNoContent)
			return
		}
		next.ServeHTTP(w, r)
	})
}

// parseOrigins reads ALLOWED_ORIGINS: comma-separated, spaces and empty items ignored.
func parseOrigins(value string) map[string]bool {
	origins := map[string]bool{}
	for _, origin := range strings.Split(value, ",") {
		if origin = strings.TrimSpace(origin); origin != "" {
			origins[origin] = true
		}
	}
	return origins
}

// statusRecorder remembers the status written by a handler, for the log.
type statusRecorder struct {
	http.ResponseWriter
	status int
}

func (s *statusRecorder) WriteHeader(status int) {
	s.status = status
	s.ResponseWriter.WriteHeader(status)
}

// Unwrap gives http.ResponseController the writer inside, to change its deadline.
func (s *statusRecorder) Unwrap() http.ResponseWriter { return s.ResponseWriter }

// logRequests logs one line per request: method, route, status, duration. Never the IP address nor the body
// (docs/architecture.md § Security of the API). Successful health checks are not logged: Docker makes one every
// 30 s, and the page one per visit (about 2,900 useless lines a day).
func logRequests(logger *slog.Logger, routeName func(string) string, next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		start := time.Now()
		recorder := &statusRecorder{ResponseWriter: w, status: http.StatusOK}
		next.ServeHTTP(recorder, r)
		route := routeName(r.URL.Path)
		if route == "/v1/health" && recorder.status == http.StatusOK {
			return
		}
		method := r.Method
		if len(method) > 10 {
			method = "other"
		}
		logger.Info("request", "method", method, "route", route, "status", recorder.status,
			"ms", time.Since(start).Milliseconds())
	})
}

// writeRetry refuses for now: the code, and when to come back (the Retry-After header and the body, in seconds).
func writeRetry(w http.ResponseWriter, status int, code string, seconds int) {
	w.Header().Set("Retry-After", strconv.Itoa(seconds))
	writeJSON(w, status, map[string]any{"error": code, "retryAfter": seconds})
}

// writeError answers a fixed error code, never anything taken from the request.
func writeError(w http.ResponseWriter, status int, code string) {
	writeJSON(w, status, map[string]string{"error": code})
}

func writeJSON(w http.ResponseWriter, status int, body any) {
	h := w.Header()
	h.Set("Content-Type", "application/json")
	h.Set("X-Content-Type-Options", "nosniff")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(body)
}
