// Command middleware is the front door of Rendez-vous: it validates the page's requests, applies the limits, asks the
// routing engine of the city (engine/: the whole method, every time, the trips and the paths) and answers the proposals with the
// city's times (docs/architecture.md): GET /v1/health and /v1/cities, then for each city POST /v1/<city>/proposals and
// /v1/<city>/place, GET /v1/<city>/places; it also keeps the visitors' feedback (POST /v1/feedback).
//
// Configuration, by environment variables:
//
//	ALLOWED_ORIGINS  comma-separated origins allowed by CORS, e.g. "https://onsevoitou.fr"
//	ENGINES          the cities and their engines, e.g. "toulouse=http://engine:8091,lyon=http://engine-lyon:8091": the id
//	                 of each city's configuration (cities/); the first one is the city of the routes without a city
//	LISTEN_ADDR      where to listen (default :8080)
//	FEEDBACK_DIR     where the visitors' feedback is written (POST /v1/feedback); unset or not writable, the feedback is
//	                 refused as unavailable, the rest works
//	MAX_COMPUTATIONS computations at once for the whole service (default 4; raised for a load test)
//
// With -healthcheck, it queries the health of the server running on this machine and exits (0: healthy):
// Docker calls it, since the image has no shell nor wget.
package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"log/slog"
	"net/http"
	"os"
	"os/signal"
	"strconv"
	"syscall"
	"time"
)

const defaultAddr = ":8080"

// maxComputationsFrom reads MAX_COMPUTATIONS, the computations at once for the whole service (raised for a load test,
// docs/architecture.md § Load test): maxComputations when empty, else a whole number from 1 to 10,000.
func maxComputationsFrom(text string) (int, error) {
	if text == "" {
		return maxComputations, nil
	}
	n, err := strconv.Atoi(text)
	if err != nil || n < 1 || n > 10_000 {
		return 0, fmt.Errorf("MAX_COMPUTATIONS: a whole number from 1 to 10000, not %q", text)
	}
	return n, nil
}

func main() {
	healthcheck := flag.Bool("healthcheck", false, "query the local server's health and exit (0: healthy)")
	flag.Parse()
	if *healthcheck {
		os.Exit(checkHealth("http://127.0.0.1" + defaultAddr + "/v1/health"))
	}

	logger := slog.New(slog.NewJSONHandler(os.Stdout, nil))
	origins := parseOrigins(os.Getenv("ALLOWED_ORIGINS"))
	if len(origins) == 0 {
		logger.Error("ALLOWED_ORIGINS is empty")
		os.Exit(1)
	}

	listenAddr := os.Getenv("LISTEN_ADDR")
	if listenAddr == "" {
		listenAddr = defaultAddr
	}
	computations, err := maxComputationsFrom(os.Getenv("MAX_COMPUTATIONS"))
	if err != nil {
		logger.Error(err.Error())
		os.Exit(1)
	}
	// The calls to an engine in flight: one per computation running (the engine spreads a request's searches over its
	// threads itself)
	cities, err := parseEngines(os.Getenv("ENGINES"), computations)
	if err != nil {
		logger.Error(err.Error())
		os.Exit(1)
	}
	svc := newService(cities, logger)
	watching, stopWatching := context.WithCancel(context.Background())
	defer stopWatching()
	for _, city := range cities {
		go city.watch(watching, logger)
	}
	svc.slots = make(chan struct{}, computations)
	logger.Info("computations at once", "max", computations)
	stopPurge := make(chan struct{})
	defer close(stopPurge)
	go svc.limits.purgeEvery(clientsPurgeEvery, stopPurge)
	go svc.places.purgeEvery(clientsPurgeEvery, stopPurge)
	go svc.files.purgeEvery(clientsPurgeEvery, stopPurge)
	go svc.feedbackLimits.purgeEvery(clientsPurgeEvery, stopPurge)
	if store, err := newFeedbackStore(os.Getenv("FEEDBACK_DIR")); err != nil {
		logger.Error("feedback disabled", "error", err.Error())
	} else {
		svc.feedback = store
		go store.purgeEvery(feedbackPurgeEvery, stopPurge, logger)
	}

	server := &http.Server{
		Addr:    listenAddr,
		Handler: newHandler(origins, logger, svc),
		// Timeouts: a client cannot hold a connection by sending its request slowly
		ReadHeaderTimeout: 5 * time.Second,
		ReadTimeout:       10 * time.Second,
		WriteTimeout:      30 * time.Second,
		IdleTimeout:       120 * time.Second,
		MaxHeaderBytes:    8 << 10,
	}

	// On SIGTERM (docker stop) or SIGINT, stop accepting connections and let the running requests finish
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	defer stop()
	shutdownDone := make(chan struct{})
	go func() {
		<-ctx.Done()
		shutdownCtx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		if err := server.Shutdown(shutdownCtx); err != nil {
			logger.Error("shutdown", "error", err)
		}
		close(shutdownDone)
	}()

	logger.Info("listening", "addr", listenAddr, "origins", len(origins))
	if err := server.ListenAndServe(); !errors.Is(err, http.ErrServerClosed) {
		logger.Error("server", "error", err)
		os.Exit(1)
	}
	<-shutdownDone
	logger.Info("stopped")
}

// checkHealth returns the exit code of -healthcheck: 0 when the server answers 200 in time, 1 otherwise.
func checkHealth(url string) int {
	client := &http.Client{Timeout: 2 * time.Second}
	res, err := client.Get(url)
	if err != nil {
		return 1
	}
	defer res.Body.Close()
	if res.StatusCode != http.StatusOK {
		return 1
	}
	return 0
}
