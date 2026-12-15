// Command loadtest sends computations (POST /v1/proposals) to the middleware at increasing concurrency, then all at
// once, and writes every request's outcome (docs/architecture.md § Load test). It runs on the server, in a throwaway
// container on the Docker network of Caddy and the middleware, and calls the middleware directly: each request gives
// an X-Forwarded-For of its own (RFC 2544 benchmarking addresses), so the per-client limits do not stop the test while
// the service's own limits (computations at once, waiting, deadlines) are the ones measured.
//
//	loadtest -questions questions.json -out results.jsonl [-steps 1,2,4,6,8] [-step 2m] [-pause 20s] [-spike 20]
//
// Questions: a JSON array of request bodies (scripts/load/questions.js). Each step runs N workers for the step's
// duration, each sending its next question once the previous one is answered (closed loop); then, after a pause, the
// spike sends that many questions at the same instant.
package main

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"
)

// Result is one request's outcome, a line of the output file.
type Result struct {
	Step      string  `json:"step"`  // "c4" for 4 workers, "spike20"
	Start     float64 `json:"start"` // seconds since the test began
	Seconds   float64 `json:"seconds"`
	Status    int     `json:"status"` // 0: no answer (connection error, client timeout)
	Error     string  `json:"error,omitempty"`
	PlaceType string  `json:"placeType"`
	Bytes     int     `json:"bytes"`
}

// Summary of a step.
type Summary struct {
	Step          string
	Count, OK     int
	Codes         map[string]int // "200", "503 busy", "0 timeout"…
	P50, P95, Max float64        // seconds, answers 200 only
	OKPerMinute   float64
	MeanOK        map[string]float64 // per place type, seconds
}

func main() {
	url := flag.String("url", "http://middleware:8080/v1/toulouse/proposals", "the middleware's computation endpoint")
	questionsFile := flag.String("questions", "questions.json", "JSON array of request bodies")
	out := flag.String("out", "results.jsonl", "one line per request")
	stepsFlag := flag.String("steps", "1,2,4,6,8", "workers of each step")
	stepLength := flag.Duration("step", 2*time.Minute, "length of a step")
	pause := flag.Duration("pause", 20*time.Second, "rest between steps")
	spike := flag.Int("spike", 20, "questions sent at once at the end (0: none)")
	flag.Parse()

	var questions []json.RawMessage
	raw, err := os.ReadFile(*questionsFile)
	if err == nil {
		err = json.Unmarshal(raw, &questions)
	}
	if err != nil || len(questions) == 0 {
		log.Fatalf("questions: %v (%d read)", err, len(questions))
	}
	steps, err := parseSteps(*stepsFlag)
	if err != nil {
		log.Fatal(err)
	}
	file, err := os.Create(*out)
	if err != nil {
		log.Fatal(err)
	}
	defer file.Close()

	t := &tester{url: *url, questions: questions, began: time.Now(), out: json.NewEncoder(file),
		client: &http.Client{Timeout: 60 * time.Second}}
	var summaries []Summary
	for i, workers := range steps {
		if i > 0 {
			time.Sleep(*pause)
		}
		name := "c" + strconv.Itoa(workers)
		log.Printf("step %s: %d workers for %s", name, workers, *stepLength)
		results := t.closedLoop(name, workers, *stepLength)
		summaries = append(summaries, summarize(name, results, stepLength.Seconds()))
	}
	if *spike > 0 {
		time.Sleep(*pause)
		name := "spike" + strconv.Itoa(*spike)
		log.Printf("step %s", name)
		start := time.Now()
		results := t.spike(name, *spike)
		summaries = append(summaries, summarize(name, results, time.Since(start).Seconds()))
	}
	for _, s := range summaries {
		fmt.Println(s)
	}
}

func parseSteps(value string) ([]int, error) {
	var steps []int
	for _, item := range strings.Split(value, ",") {
		n, err := strconv.Atoi(strings.TrimSpace(item))
		if err != nil || n < 1 {
			return nil, fmt.Errorf("steps: %q is not a number of workers", item)
		}
		steps = append(steps, n)
	}
	return steps, nil
}

type tester struct {
	url       string
	questions []json.RawMessage
	began     time.Time
	client    *http.Client
	sent      atomic.Int64 // requests sent: picks the question and the client address
	mu        sync.Mutex   // guards out
	out       *json.Encoder
}

// closedLoop runs workers that each send a question, wait for its answer, and send the next one, until the step ends.
func (t *tester) closedLoop(step string, workers int, length time.Duration) []Result {
	end := time.Now().Add(length)
	var mu sync.Mutex
	var results []Result
	var wg sync.WaitGroup
	for w := 0; w < workers; w++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for time.Now().Before(end) {
				r := t.send(step)
				mu.Lock()
				results = append(results, r)
				mu.Unlock()
			}
		}()
	}
	wg.Wait()
	return results
}

// spike sends n questions at the same instant.
func (t *tester) spike(step string, n int) []Result {
	results := make([]Result, n)
	var wg sync.WaitGroup
	gate := make(chan struct{})
	for i := 0; i < n; i++ {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			<-gate
			results[i] = t.send(step)
		}(i)
	}
	close(gate)
	wg.Wait()
	return results
}

func (t *tester) send(step string) Result {
	n := t.sent.Add(1) - 1
	question := t.questions[n%int64(len(t.questions))]
	var kind struct {
		PlaceType string `json:"placeType"`
	}
	_ = json.Unmarshal(question, &kind)
	r := Result{Step: step, Start: time.Since(t.began).Seconds(), PlaceType: kind.PlaceType}

	req, err := http.NewRequest(http.MethodPost, t.url, bytes.NewReader(question))
	if err != nil {
		log.Fatal(err)
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-Forwarded-For", benchmarkAddress(n))
	start := time.Now()
	res, err := t.client.Do(req)
	if err != nil {
		r.Seconds = time.Since(start).Seconds()
		r.Error = "no_answer"
	} else {
		body, _ := io.ReadAll(res.Body)
		res.Body.Close()
		r.Seconds = time.Since(start).Seconds()
		r.Status, r.Bytes = res.StatusCode, len(body)
		if res.StatusCode != http.StatusOK {
			var e struct {
				Error string `json:"error"`
			}
			_ = json.Unmarshal(body, &e)
			r.Error = e.Error
		}
	}
	t.mu.Lock()
	_ = t.out.Encode(r)
	t.mu.Unlock()
	return r
}

// benchmarkAddress is the n-th address of 198.18.0.0/15 (RFC 2544, reserved for benchmarks): a client of its own.
func benchmarkAddress(n int64) string {
	n %= 1 << 17
	return fmt.Sprintf("198.%d.%d.%d", 18+n>>16, n>>8&255, n&255)
}

func summarize(step string, results []Result, seconds float64) Summary {
	s := Summary{Step: step, Count: len(results), Codes: map[string]int{}, MeanOK: map[string]float64{}}
	var times []float64
	perType := map[string][]float64{}
	for _, r := range results {
		code := strconv.Itoa(r.Status)
		if r.Error != "" {
			code += " " + r.Error
		}
		s.Codes[code]++
		if r.Status == http.StatusOK {
			times = append(times, r.Seconds)
			perType[r.PlaceType] = append(perType[r.PlaceType], r.Seconds)
		}
	}
	s.OK = len(times)
	if len(times) > 0 {
		sort.Float64s(times)
		s.P50, s.P95, s.Max = percentile(times, 0.50), percentile(times, 0.95), times[len(times)-1]
	}
	if seconds > 0 {
		s.OKPerMinute = float64(s.OK) * 60 / seconds
	}
	for kind, ts := range perType {
		sum := 0.0
		for _, x := range ts {
			sum += x
		}
		s.MeanOK[kind] = sum / float64(len(ts))
	}
	return s
}

// percentile of sorted values, by the nearest rank.
func percentile(sorted []float64, p float64) float64 {
	rank := int(p*float64(len(sorted))+0.999999) - 1
	if rank < 0 {
		rank = 0
	}
	return sorted[rank]
}

func (s Summary) String() string {
	codes := make([]string, 0, len(s.Codes))
	for code, n := range s.Codes {
		codes = append(codes, fmt.Sprintf("%s: %d", code, n))
	}
	sort.Strings(codes)
	kinds := make([]string, 0, len(s.MeanOK))
	for kind, mean := range s.MeanOK {
		kinds = append(kinds, fmt.Sprintf("%s %.2f s", kind, mean))
	}
	sort.Strings(kinds)
	return fmt.Sprintf("%-8s %4d requests, %4d ok (%.1f/min) | p50 %.2f s, p95 %.2f s, max %.2f s | %s | mean %s",
		s.Step, s.Count, s.OK, s.OKPerMinute, s.P50, s.P95, s.Max, strings.Join(codes, ", "), strings.Join(kinds, ", "))
}
