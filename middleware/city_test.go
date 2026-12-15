package main

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

var toulouse = func() *time.Location {
	location, err := time.LoadLocation("Europe/Paris")
	if err != nil {
		panic(err)
	}
	return location
}()

// cityAnswer is what the engine of a city says of it (GET /v1/city), with a timetable of these days.
func cityAnswer(id, name, timezone, first, last, places string) string {
	return fmt.Sprintf(`{"id":%q,"name":%q,"timezone":%q,"area":{"minLat":43.42,"maxLat":43.75,"minLon":1.2,"maxLon":1.62},
		"startArea":{"minLat":43.32,"maxLat":43.85,"minLon":1.1,"maxLon":1.72},"center":{"lat":43.6,"lon":1.44},"days":[%q,%q],
		"credits":["The Network"],"places":%q}`, id, name, timezone, first, last, places)
}

// infoOf is that answer, read and checked.
func infoOf(t *testing.T, answer string) *CityInfo {
	t.Helper()
	var info CityInfo
	if err := json.Unmarshal([]byte(answer), &info); err != nil {
		t.Fatal(err)
	}
	if err := info.check(); err != nil {
		t.Fatal(err)
	}
	return &info
}

// citiesOf is Toulouse alone, served by this engine, its timetable from yesterday to a month from now.
func citiesOf(t *testing.T, engine *EngineClient) []*City {
	t.Helper()
	city := &City{ID: "toulouse", engine: engine}
	now := time.Now().In(toulouse)
	city.info.Store(infoOf(t, cityAnswer("toulouse", "Toulouse", "Europe/Paris",
		now.AddDate(0, 0, -1).Format(dayLayout), now.AddDate(0, 0, 30).Format(dayLayout), "v1")))
	city.available.Store(true)
	return []*City{city}
}

func gzipped(text string) []byte {
	var b bytes.Buffer
	w := gzip.NewWriter(&b)
	io.WriteString(w, text)
	w.Close()
	return b.Bytes()
}

// cityEngine is a fake engine that only says what it serves, which a test may change.
type cityEngine struct {
	city  atomic.Value // string: the answer of /v1/city; "" fails
	files atomic.Int32 // the times the places file was asked
}

func (e *cityEngine) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	answer := e.city.Load().(string)
	var said struct{ Places string }
	_ = json.Unmarshal([]byte(answer), &said)
	switch {
	case answer == "":
		w.WriteHeader(http.StatusInternalServerError)
	case r.URL.Path == "/v1/city":
		io.WriteString(w, answer)
	case r.URL.Path == "/v1/places":
		e.files.Add(1)
		w.Header().Set("Content-Encoding", "gzip")
		w.Header().Set("ETag", `"`+said.Places+`"`)
		w.Write(gzipped(`{"places":"` + said.Places + `"}`))
	default:
		w.WriteHeader(http.StatusNotFound)
	}
}

// startCity is a city and its fake engine, not asked yet.
func startCity(t *testing.T, id, answer string) (*City, *cityEngine) {
	t.Helper()
	engine := &cityEngine{}
	engine.city.Store(answer)
	server := httptest.NewServer(engine)
	t.Cleanup(server.Close)
	cities, err := parseEngines(id+"="+server.URL, 1)
	if err != nil {
		t.Fatal(err)
	}
	return cities[0], engine
}

func TestACityFollowsItsEngine(t *testing.T) {
	city, engine := startCity(t, "lyon", cityAnswer("lyon", "Lyon", "Europe/Paris", "20261215", "20270110", "v1"))
	refresh := func() error { return city.refresh(context.Background()) }
	if err := refresh(); err != nil {
		t.Fatal(err)
	}
	if info := city.info.Load(); info.Name != "Lyon" || info.StartArea.MaxLat != 43.85 || !city.available.Load() {
		t.Errorf("info %+v", info)
	}
	// The same version: its file is not asked again
	if err := refresh(); err != nil || engine.files.Load() != 1 {
		t.Errorf("%v, the file asked %d times", err, engine.files.Load())
	}
	// A new version, with other days
	engine.city.Store(cityAnswer("lyon", "Lyon", "Europe/Paris", "20261215", "20270210", "v2"))
	if err := refresh(); err != nil || city.places.Load().version != "v2" || city.info.Load().Days[1] != "20270210" {
		t.Errorf("%v, places %s, days %v", err, city.places.Load().version, city.info.Load().Days)
	}
	// The engine lost: what was known stays, the city said not available
	engine.city.Store("")
	if err := refresh(); err == nil || city.available.Load() || city.info.Load() == nil || city.places.Load() == nil {
		t.Errorf("%v, available %v", err, city.available.Load())
	}
}

func TestAnswersOfAnEngineRefused(t *testing.T) {
	for name, answer := range map[string]string{
		"another city":    cityAnswer("toulouse", "Toulouse", "Europe/Paris", "20261215", "20270110", "v1"),
		"no time zone":    cityAnswer("lyon", "Lyon", "", "20261215", "20270110", "v1"),
		"a wrong one":     cityAnswer("lyon", "Lyon", "Europe/Lyon", "20261215", "20270110", "v1"),
		"a wrong day":     cityAnswer("lyon", "Lyon", "Europe/Paris", "2026-12-15", "20270110", "v1"),
		"no name":         cityAnswer("lyon", "", "Europe/Paris", "20261215", "20270110", "v1"),
		"no places":       cityAnswer("lyon", "Lyon", "Europe/Paris", "20261215", "20270110", ""),
		"no center":       strings.Replace(cityAnswer("lyon", "Lyon", "Europe/Paris", "20261215", "20270110", "v1"), `"center"`, `"middle"`, 1),
		"something else":  `[]`,
		"an older engine": `{"status":"ok"}`,
	} {
		city, _ := startCity(t, "lyon", answer)
		if err := city.refresh(context.Background()); err == nil || city.info.Load() != nil || city.available.Load() {
			t.Errorf("%s: taken (%v)", name, err)
		}
	}
}

// Two cities: each question goes to the engine of its city, and the routes without a city to the first one.
func TestEachCityHasItsEngine(t *testing.T) {
	first, askedFirst := scriptedEngine(t)
	second, askedSecond := scriptedEngine(t)
	cities := append(citiesOf(t, first), citiesOf(t, second)...)
	cities[1].ID = "lyon"
	var logs bytes.Buffer
	logger := slog.New(slog.NewTextHandler(&logs, nil))
	handler := newHandler(parseOrigins(siteOrigin), logger, newService(cities, logger))
	count := func(s *scripted) int { s.mu.Lock(); defer s.mu.Unlock(); return len(s.questions) }
	for _, c := range []struct {
		path          string
		first, second int
	}{
		{"/v1/proposals", 1, 0}, {"/v1/place", 2, 0},
		{"/v1/toulouse/proposals", 3, 0}, {"/v1/toulouse/place", 4, 0},
		{"/v1/lyon/proposals", 4, 1}, {"/v1/lyon/place", 4, 2},
	} {
		question := placeBody(`"node/1"`)
		if strings.HasSuffix(c.path, "proposals") {
			question = strings.Replace(question, `"place": "node/1",`, "", 1)
		}
		res := post(handler, c.path, question)
		if res.StatusCode != http.StatusOK || count(askedFirst) != c.first || count(askedSecond) != c.second {
			t.Errorf("%s: status %d, %d and %d questions, want %d and %d", c.path, res.StatusCode, count(askedFirst),
				count(askedSecond), c.first, c.second)
		}
		if !strings.Contains(logs.String(), "route="+c.path+" ") {
			t.Errorf("%s not in the logs", c.path)
		}
	}
	// A city not served: refused, and not named in the logs
	logs.Reset()
	if res := post(handler, "/v1/paris/proposals", "{}"); res.StatusCode != http.StatusNotFound || body(t, res) != `{"error":"unknown_city"}` {
		t.Errorf("status %d", res.StatusCode)
	}
	if !strings.Contains(logs.String(), "route=other") || strings.Contains(logs.String(), "paris") {
		t.Errorf("logs: %s", logs.String())
	}
}

func post(handler http.Handler, path, text string) *http.Response {
	req := httptest.NewRequest(http.MethodPost, path, strings.NewReader(text))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	handler.ServeHTTP(rec, req)
	return rec.Result()
}

// The city's own time and days: 23:30 in Toulouse is already the next day, after the timetable's last, in Helsinki.
func TestTheTimeIsTheCitys(t *testing.T) {
	now := time.Date(2026, 12, 15, 23, 0, 0, 0, toulouse)
	question := strings.Replace(validBody, "2026-11-09T19:00", "2026-12-15T23:30", 1)
	ask := func(timezone, last string) (Question, *requestError) {
		req := httptest.NewRequest(http.MethodPost, "/v1/city/proposals", strings.NewReader(question))
		req.Header.Set("Content-Type", "application/json")
		info := infoOf(t, cityAnswer("city", "City", timezone, "20261201", last, "v1"))
		return readQuestion(httptest.NewRecorder(), req, info, now)
	}
	if q, refusal := ask("Europe/Paris", "20261215"); refusal != nil || !q.MeetingTime.Equal(now.Add(30*time.Minute)) {
		t.Errorf("Paris: %v, %v", q.MeetingTime, refusal)
	}
	if _, refusal := ask("Europe/Paris", "20261214"); refusal == nil || refusal.code != "time_out_of_range" {
		t.Errorf("after the timetable's last day: %v", refusal)
	}
	if _, refusal := ask("Europe/Helsinki", "20261231"); refusal == nil || refusal.code != "time_out_of_range" {
		t.Errorf("22:30 in Paris, half an hour ago: %v", refusal)
	}
	if q, refusal := ask("Atlantic/Canary", "20261231"); refusal != nil || !q.MeetingTime.Equal(now.Add(90*time.Minute)) {
		t.Errorf("Canary: %v, %v", q.MeetingTime, refusal)
	}
}

func TestTheCitiesRoute(t *testing.T) {
	known, engine := startCity(t, "lyon", cityAnswer("lyon", "Lyon", "Europe/Paris", "20261215", "20270110", "v1"))
	never, _ := startCity(t, "paris", "")
	logger := slog.New(slog.NewTextHandler(io.Discard, nil))
	handler := newHandler(parseOrigins(siteOrigin), logger, newService([]*City{never, known}, logger))
	get := func(path string, headers map[string]string) *http.Response {
		req := httptest.NewRequest(http.MethodGet, path, nil)
		for name, value := range headers {
			req.Header.Set(name, value)
		}
		rec := httptest.NewRecorder()
		handler.ServeHTTP(rec, req)
		return rec.Result()
	}
	if got := body(t, get("/v1/cities", nil)); got != `{"cities":[]}` {
		t.Errorf("before any answer: %s", got)
	}
	for _, path := range []string{"/v1/lyon/places", "/v1/paris/places"} {
		if res := get(path, nil); res.StatusCode != http.StatusServiceUnavailable {
			t.Errorf("%s before any answer: status %d", path, res.StatusCode)
		}
	}
	if res := post(handler, "/v1/paris/proposals", validBody); res.StatusCode != http.StatusServiceUnavailable || body(t, res) != `{"error":"engine_unavailable"}` {
		t.Errorf("a question before any answer: status %d", res.StatusCode)
	}

	if err := known.refresh(context.Background()); err != nil {
		t.Fatal(err)
	}
	want := `{"cities":[{"id":"lyon","name":"Lyon","timezone":"Europe/Paris",` +
		`"area":{"minLat":43.42,"maxLat":43.75,"minLon":1.2,"maxLon":1.62},` +
		`"startArea":{"minLat":43.32,"maxLat":43.85,"minLon":1.1,"maxLon":1.72},"center":{"lat":43.6,"lon":1.44},` +
		`"days":["20261215","20270110"],"credits":["The Network"],"places":"v1","available":true}]}`
	if got := body(t, get("/v1/cities", nil)); got != want {
		t.Errorf("cities %s", got)
	}

	// The places file: as it is, then not sent again while its version is the same
	res := get("/v1/lyon/places", nil)
	unzipped, err := gzip.NewReader(res.Body)
	if err != nil {
		t.Fatal(err)
	}
	text, _ := io.ReadAll(unzipped)
	if string(text) != `{"places":"v1"}` || res.Header.Get("ETag") != `"v1"` || res.Header.Get("Content-Encoding") != "gzip" ||
		res.Header.Get("Cache-Control") != "no-cache" || res.Header.Get("Content-Type") != "application/json" {
		t.Errorf("places %s, %v", text, res.Header)
	}
	if res := get("/v1/lyon/places", map[string]string{"If-None-Match": `"v1"`}); res.StatusCode != http.StatusNotModified {
		t.Errorf("the same version: status %d", res.StatusCode)
	}
	if res := get("/v1/lyon/places", map[string]string{"If-None-Match": `"v0"`}); res.StatusCode != http.StatusOK {
		t.Errorf("an older version: status %d", res.StatusCode)
	}

	// The engine lost: still listed, not available, its places still given
	engine.city.Store("")
	_ = known.refresh(context.Background())
	if got := body(t, get("/v1/cities", nil)); !strings.Contains(got, `"available":false`) {
		t.Errorf("cities %s", got)
	}
	for k := 3; k < filesPerMinute; k++ {
		if res := get("/v1/lyon/places", nil); res.StatusCode != http.StatusOK {
			t.Fatalf("file %d: status %d", k+1, res.StatusCode)
		}
	}
	if res := get("/v1/lyon/places", nil); res.StatusCode != http.StatusTooManyRequests {
		t.Errorf("file %d in the minute: status %d", filesPerMinute+1, res.StatusCode)
	}
	if res := post(handler, "/v1/lyon/places", "{}"); res.StatusCode != http.StatusMethodNotAllowed {
		t.Errorf("POST: status %d", res.StatusCode)
	}
}

func TestWatchLogsWhenTheEngineIsLostAndFound(t *testing.T) {
	city, _ := startCity(t, "lyon", cityAnswer("lyon", "Lyon", "Europe/Paris", "20261215", "20270110", "v1"))
	ctx, cancel := context.WithCancel(context.Background())
	var logs bytes.Buffer
	done := make(chan struct{})
	go func() { city.watch(ctx, slog.New(slog.NewTextHandler(&logs, nil))); close(done) }()
	for k := 0; k < 200 && !city.available.Load(); k++ {
		time.Sleep(10 * time.Millisecond)
	}
	cancel()
	select {
	case <-done:
	case <-time.After(5 * time.Second):
		t.Fatal("still watching")
	}
	if !strings.Contains(logs.String(), `msg="city available" city=lyon days=20261215-20270110`) {
		t.Errorf("logs: %s", logs.String())
	}
}

func TestParseEngines(t *testing.T) {
	cities, err := parseEngines(" toulouse=http://engine:8091/ , lyon=http://engine-lyon:8091,", 3)
	if err != nil || len(cities) != 2 || cities[0].ID != "toulouse" || cities[0].engine.base != "http://engine:8091" ||
		cities[1].ID != "lyon" || cap(cities[1].engine.slots) != 3 {
		t.Fatalf("%v, %v", cities, err)
	}
	for _, text := range []string{"", " , ", "toulouse", "toulouse=", "=http://engine:8091", "Toulouse=http://engine:8091",
		"a/b=http://engine:8091", "toulouse=engine:8091", "toulouse=ftp://engine", "a=http://b:1,a=http://c:1"} {
		if _, err := parseEngines(text, 1); err == nil {
			t.Errorf("%q accepted", text)
		}
	}
}
