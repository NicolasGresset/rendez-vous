package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"
)

// feedbackHandler is the whole chain with a feedback store in a fresh directory; logs go to the buffer returned.
func feedbackHandler(t *testing.T) (http.Handler, *service, *bytes.Buffer) {
	t.Helper()
	logs := &bytes.Buffer{}
	logger := slog.New(slog.NewTextHandler(logs, nil))
	svc := newService(citiesOf(t, nil), logger)
	store, err := newFeedbackStore(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	svc.feedback = store
	return newHandler(parseOrigins(siteOrigin), logger, svc), svc, logs
}

// logTimes are a log line's timestamp and durations, text or JSON.
var logTimes = regexp.MustCompile(`"?\b(time|ms|\w+_ms)"?[=:]"?[0-9TZ:.+-]+"?`)

// withoutTimes removes the timestamps and durations of logs before searching a position in them: 14:07:43.606 holds "43.6", the
// start of Toulouse's latitude.
func withoutTimes(logs string) string { return logTimes.ReplaceAllString(logs, "") }

func TestATimestampIsNotAPosition(t *testing.T) {
	for _, line := range []string{
		"time=2026-12-15T14:07:43.606Z level=INFO msg=request ms=19",
		`{"time":"2026-12-15T15:07:43.606123+01:00","level":"INFO","proposals_ms":43.61,"ms":43.6}`,
	} {
		if strings.Contains(withoutTimes(line), "43.6") {
			t.Errorf("the time is still in %s", withoutTimes(line))
		}
		if !strings.Contains(withoutTimes(line+" lat=43.6045"), "43.6045") {
			t.Errorf("a position is removed from %s", line)
		}
	}
}

func postFeedback(handler http.Handler, body, client string) *http.Response {
	req := httptest.NewRequest(http.MethodPost, "/v1/feedback", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Origin", siteOrigin)
	req.Header.Set("X-Forwarded-For", client)
	rec := httptest.NewRecorder()
	handler.ServeHTTP(rec, req)
	return rec.Result()
}

// stored reads the feedback files of the store, oldest first.
func stored(t *testing.T, svc *service) []Feedback {
	t.Helper()
	entries, err := os.ReadDir(svc.feedback.dir)
	if err != nil {
		t.Fatal(err)
	}
	var all []Feedback
	for _, e := range entries {
		raw, err := os.ReadFile(filepath.Join(svc.feedback.dir, e.Name()))
		if err != nil {
			t.Fatal(err)
		}
		var f Feedback
		if err := json.Unmarshal(raw, &f); err != nil {
			t.Fatalf("%s: %v", e.Name(), err)
		}
		all = append(all, f)
	}
	return all
}

// recordedAnswers are the answers of the page's fixture (scripts/fixtures/rendez-vous.json): a real proposals answer and
// a real place answer, as the page receives them.
func recordedAnswers(t *testing.T) (proposals, place json.RawMessage) {
	t.Helper()
	raw, err := os.ReadFile("../scripts/fixtures/rendez-vous.json")
	if err != nil {
		t.Fatal(err)
	}
	var fixture struct {
		Answers map[string]struct{ Text string } `json:"answers"`
	}
	if err := json.Unmarshal(raw, &fixture); err != nil {
		t.Fatal(err)
	}
	return json.RawMessage(fixture.Answers["/v1/toulouse/proposals"].Text), json.RawMessage(fixture.Answers["/v1/toulouse/place"].Text)
}

const twoPlaced = `[{"lat":43.6045,"lon":1.4440,"modes":["walk","transit"],"people":1},{"lat":43.5560,"lon":1.4750,"modes":[],"people":20}]`

func TestFeedbackWithTheWholeStateIsStored(t *testing.T) {
	handler, svc, logs := feedbackHandler(t)
	proposals, place := recordedAnswers(t)
	body := fmt.Sprintf(`{"rating":4,"comment":"  Le bar proposé est fermé le lundi  ","phone":true,"state":{
		"meetingTime":"2026-11-08T12:30","placeType":"restaurant","participants":%s,"answer":%s,"places":[%s],"selected":2}}`,
		twoPlaced, proposals, place)
	res := postFeedback(handler, body, "203.0.113.7")
	if res.StatusCode != http.StatusOK {
		t.Fatalf("status %d: %s", res.StatusCode, readAll(t, res))
	}
	all := stored(t, svc)
	if len(all) != 1 {
		t.Fatalf("%d files, want 1", len(all))
	}
	f := all[0]
	if *f.Rating != 4 || f.Comment != "Le bar proposé est fermé le lundi" || !f.Phone || time.Since(f.Received) > time.Minute {
		t.Errorf("stored %+v", f)
	}
	s := f.State
	if s == nil || s.MeetingTime != "2026-11-08T12:30" || s.PlaceType != "restaurant" || len(s.Participants) != 2 ||
		s.Participants[1].People != 20 || len(s.Places) != 1 || *s.Selected != 2 {
		t.Fatalf("state %+v", s)
	}
	// The answer comes back whole: the same JSON as the one the page received
	var sent, kept any
	_ = json.Unmarshal(proposals, &sent)
	again, _ := json.Marshal(s.Answer)
	_ = json.Unmarshal(again, &kept)
	if fmt.Sprint(sent) != fmt.Sprint(kept) {
		t.Error("the answer stored differs from the one sent")
	}
	// Nothing of the feedback in the logs
	if strings.Contains(logs.String(), "fermé") || strings.Contains(withoutTimes(logs.String()), "43.6") {
		t.Errorf("logs: %s", logs.String())
	}
	if !strings.Contains(logs.String(), "route=/v1/feedback") {
		t.Errorf("the request is not logged by its route: %s", logs.String())
	}
}

// The city of the feedback: the one sent, else the first served (a page opened before the cities). A participant out of
// its area is kept: the visitor may write about it.
func TestFeedbackCity(t *testing.T) {
	handler, svc, _ := feedbackHandler(t)
	lyon := &City{ID: "lyon"} // its engine never answered: the feedback does not need it
	svc.cities = append(svc.cities, lyon)
	for sent, want := range map[string]string{"": "toulouse", `"city":"lyon",`: "lyon", `"city":"toulouse",`: "toulouse"} {
		body := `{"rating":3,"phone":false,"state":{` + sent + `"participants":[{"lat":48.85,"lon":2.35,"modes":[],"people":1}]}}`
		if res := postFeedback(handler, body, "203.0.113.7"); res.StatusCode != http.StatusOK {
			t.Fatalf("%q: status %d", sent, res.StatusCode)
		}
		f := stored(t, svc)[0]
		if f.State.City != want || f.State.Participants[0].Lat != 48.85 {
			t.Errorf("%q: stored %+v", sent, f.State)
		}
		entries, _ := os.ReadDir(svc.feedback.dir)
		for _, e := range entries {
			os.Remove(filepath.Join(svc.feedback.dir, e.Name()))
		}
	}
}

func TestFeedbackWithoutStateNorRating(t *testing.T) {
	handler, svc, _ := feedbackHandler(t)
	if res := postFeedback(handler, `{"comment":"Les icônes sont trop petites","phone":false}`, "203.0.113.7"); res.StatusCode != http.StatusOK {
		t.Fatalf("status %d", res.StatusCode)
	}
	f := stored(t, svc)[0]
	if f.Rating != nil || f.State != nil || f.Comment != "Les icônes sont trop petites" {
		t.Errorf("stored %+v", f)
	}
	raw, _ := json.Marshal(f)
	if strings.Contains(string(raw), "rating") || strings.Contains(string(raw), "state") {
		t.Errorf("absent fields written: %s", raw)
	}
}

func TestFeedbackRefusals(t *testing.T) {
	proposals, _ := recordedAnswers(t)
	longComment := strings.Repeat("é", maxCommentRunes+1)
	cases := []struct{ name, body, code string }{
		{"nothing to say", `{"comment":"   ","phone":false}`, "empty_feedback"},
		{"rating 0", `{"rating":0,"phone":false}`, "invalid_rating"},
		{"rating 6", `{"rating":6,"phone":false}`, "invalid_rating"},
		{"comment too long", `{"comment":"` + longComment + `","phone":false}`, "invalid_comment"},
		{"no phone", `{"rating":3}`, "invalid_json"},
		{"unknown field", `{"rating":3,"phone":false,"email":"x@y.z"}`, "invalid_json"},
		{"unknown field in the answer", `{"rating":3,"phone":false,"state":{"participants":[],"answer":{"html":"<b>"}}}`, "invalid_json"},
		{"out of the Earth", `{"rating":3,"phone":false,"state":{"participants":[{"lat":148.85,"lon":2.35,"modes":[],"people":1}]}}`, "invalid_position"},
		{"a city not served", `{"rating":3,"phone":false,"state":{"city":"paris","participants":[]}}`, "unknown_city"},
		{"unknown mode", `{"rating":3,"phone":false,"state":{"participants":[{"lat":43.6,"lon":1.44,"modes":["plane"],"people":1}]}}`, "invalid_modes"},
		{"no people", `{"rating":3,"phone":false,"state":{"participants":[{"lat":43.6,"lon":1.44,"modes":[]}]}}`, "invalid_people"},
		{"bad time", `{"rating":3,"phone":false,"state":{"meetingTime":"demain","participants":[]}}`, "invalid_time"},
		{"bad place type", `{"rating":3,"phone":false,"state":{"placeType":"club","participants":[]}}`, "invalid_place_type"},
		{"selected without answer", `{"rating":3,"phone":false,"state":{"participants":[],"selected":0}}`, "invalid_selected"},
		{"selected beyond the answer", `{"rating":3,"phone":false,"state":{"participants":[],"answer":` + string(proposals) + `,"selected":999}}`, "invalid_selected"},
		{"proposal outside the places", `{"rating":3,"phone":false,"state":{"participants":[],"answer":{"meetingTime":"2026-11-08T12:30","proposals":[3],"zones":[],"places":[],"data":{"sources":{},"sha256":""}}}}`, "invalid_answer"},
		{"places without answer", `{"rating":3,"phone":false,"state":{"participants":[],"places":[{"place":{"id":"node/1","name":"","category":"","lat":43.6,"lon":1.44,"reachable":false,"trips":[]},"data":{"sources":{},"sha256":""}}]}}`, "invalid_answer"},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			handler, svc, _ := feedbackHandler(t)
			res := postFeedback(handler, c.body, "203.0.113.7")
			var got struct{ Error string }
			_ = json.NewDecoder(res.Body).Decode(&got)
			if res.StatusCode != http.StatusBadRequest || got.Error != c.code {
				t.Errorf("status %d %q, want 400 %q", res.StatusCode, got.Error, c.code)
			}
			if len(stored(t, svc)) != 0 {
				t.Error("a refused feedback was stored")
			}
		})
	}
}

func TestFeedbackBodyLimit(t *testing.T) {
	handler, _, _ := feedbackHandler(t)
	// Over 16 KB is accepted here (an answer comes back), over 512 KB is not
	if res := postFeedback(handler, `{"comment":"`+strings.Repeat("a", 1000)+`","phone":false,"state":{"participants":[],"meetingTime":"2026-11-08T12:30"`+strings.Repeat(" ", 20<<10)+`}}`, "203.0.113.7"); res.StatusCode != http.StatusOK {
		t.Errorf("20 KB: status %d", res.StatusCode)
	}
	if res := postFeedback(handler, `{"comment":"a","phone":false`+strings.Repeat(" ", maxFeedbackBytes)+`}`, "203.0.113.7"); res.StatusCode != http.StatusRequestEntityTooLarge {
		t.Errorf("512 KB: status %d", res.StatusCode)
	}
}

func TestFeedbackPerClientLimits(t *testing.T) {
	handler, svc, _ := feedbackHandler(t)
	for i := 0; i < feedbackPerHour; i++ {
		if res := postFeedback(handler, `{"rating":5,"phone":false}`, "203.0.113.7"); res.StatusCode != http.StatusOK {
			t.Fatalf("feedback %d: status %d", i+1, res.StatusCode)
		}
	}
	res := postFeedback(handler, `{"rating":5,"phone":false}`, "203.0.113.7")
	if res.StatusCode != http.StatusTooManyRequests || res.Header.Get("Retry-After") == "" {
		t.Errorf("one more in the hour: status %d", res.StatusCode)
	}
	if res := postFeedback(handler, `{"rating":5,"phone":false}`, "198.51.100.1"); res.StatusCode != http.StatusOK {
		t.Errorf("another client: status %d", res.StatusCode)
	}
	if n := len(stored(t, svc)); n != feedbackPerHour+1 {
		t.Errorf("%d stored", n)
	}
	// A refused feedback is not counted
	other := "192.0.2.9"
	for i := 0; i < feedbackPerHour+2; i++ {
		postFeedback(handler, `{"rating":9,"phone":false}`, other)
	}
	if res := postFeedback(handler, `{"rating":5,"phone":false}`, other); res.StatusCode != http.StatusOK {
		t.Errorf("after refused ones: status %d", res.StatusCode)
	}
}

func TestFeedbackPerDayLimit(t *testing.T) {
	l := newRateLimiter(feedbackPerHour, time.Hour, feedbackPerDay)
	start := time.Date(2026, 12, 9, 8, 0, 0, 0, time.UTC)
	for i := 0; i < feedbackPerDay; i++ {
		if ok, _ := l.allow("c", start.Add(time.Duration(i)*time.Hour/2)); !ok {
			t.Fatalf("feedback %d refused", i+1)
		}
	}
	ok, wait := l.allow("c", start.Add(12*time.Hour))
	if ok || wait != 12*time.Hour {
		t.Errorf("the %dth of the day: %v, wait %v", feedbackPerDay+1, ok, wait)
	}
}

func TestFeedbackStorageBounds(t *testing.T) {
	handler, svc, logs := feedbackHandler(t)
	for i := 0; i < maxFeedbackFiles; i++ {
		if err := os.WriteFile(filepath.Join(svc.feedback.dir, fmt.Sprintf("x%d.json", i)), nil, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	res := postFeedback(handler, `{"rating":5,"phone":false}`, "203.0.113.7")
	var got struct{ Error string }
	_ = json.NewDecoder(res.Body).Decode(&got)
	if res.StatusCode != http.StatusServiceUnavailable || got.Error != "feedback_unavailable" {
		t.Errorf("full: status %d %q", res.StatusCode, got.Error)
	}
	if !strings.Contains(logs.String(), "feedback storage full") {
		t.Error("a full storage is not logged")
	}
	// Not counted for the client
	if ok, _ := svc.feedbackLimits.allow("203.0.113.7", time.Now()); !ok {
		t.Error("counted")
	}

	// By size
	_, svc2, _ := feedbackHandler(t)
	if err := os.WriteFile(filepath.Join(svc2.feedback.dir, "big.json"), make([]byte, maxFeedbackStorage), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := svc2.feedback.save(Feedback{Comment: "a"}); err != errFeedbackFull {
		t.Errorf("over the size: %v", err)
	}
}

func TestFeedbackUnavailableWithoutStore(t *testing.T) {
	logger := slog.New(slog.NewTextHandler(io.Discard, nil))
	handler := newHandler(parseOrigins(siteOrigin), logger, newService(nil, logger))
	if res := postFeedback(handler, `{"rating":5,"phone":false}`, "203.0.113.7"); res.StatusCode != http.StatusServiceUnavailable {
		t.Errorf("status %d", res.StatusCode)
	}
	if _, err := newFeedbackStore(""); err == nil {
		t.Error("an empty FEEDBACK_DIR is accepted")
	}
	if _, err := newFeedbackStore(filepath.Join(t.TempDir(), "missing")); err == nil {
		t.Error("a missing directory is accepted")
	}
}

func TestFeedbackPurge(t *testing.T) {
	_, svc, _ := feedbackHandler(t)
	now := time.Date(2026, 12, 9, 12, 0, 0, 0, time.UTC)
	old := Feedback{Received: now.Add(-feedbackRetention - time.Hour), Comment: "old"}
	recent := Feedback{Received: now.Add(-feedbackRetention + time.Hour), Comment: "recent"}
	for _, f := range []Feedback{old, recent} {
		if err := svc.feedback.save(f); err != nil {
			t.Fatal(err)
		}
	}
	_ = os.WriteFile(filepath.Join(svc.feedback.dir, feedbackTmpPrefix+"half"), []byte("{"), 0o644)
	deleted, err := svc.feedback.purge(now)
	if err != nil || deleted != 1 {
		t.Fatalf("deleted %d, %v", deleted, err)
	}
	entries, _ := os.ReadDir(svc.feedback.dir)
	if len(entries) != 1 || stored(t, svc)[0].Comment != "recent" {
		t.Errorf("left: %v", entries)
	}
}

func readAll(t *testing.T, res *http.Response) string {
	t.Helper()
	b, _ := io.ReadAll(res.Body)
	return string(b)
}
