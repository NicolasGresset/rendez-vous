package main

import (
	"encoding/json"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

// askProposals posts a question for three participants, soon, to a handler on this engine.
func askProposals(t *testing.T, engine *EngineClient, deadline time.Duration, kind string, modes string) *http.Response {
	t.Helper()
	return askProposalsLogged(t, engine, deadline, kind, modes, io.Discard)
}

// askProposalsLogged is askProposals with the service's logs written to logs.
func askProposalsLogged(t *testing.T, engine *EngineClient, deadline time.Duration, kind, modes string, logs io.Writer) *http.Response {
	t.Helper()
	logger := slog.New(slog.NewJSONHandler(logs, nil))
	svc := newService(citiesOf(t, engine), logger)
	svc.deadline = deadline
	handler := newHandler(parseOrigins(siteOrigin), logger, svc)
	soon := time.Now().In(toulouse).Add(time.Hour).Truncate(15 * time.Minute).Format(timeLayout)
	body := `{"meetingTime": "` + soon + `", "placeType": "` + kind + `", "participants": [
		{"lat": 43.60331, "lon": 1.43941, "modes": ` + modes + `, "people": 1},
		{"lat": 43.6005, "lon": 1.4760, "modes": ` + modes + `, "people": 2},
		{"lat": 43.59499, "lon": 1.43368, "modes": ` + modes + `, "people": 1}]}`
	req := httptest.NewRequest(http.MethodPost, "/v1/proposals", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	handler.ServeHTTP(rec, req)
	return rec.Result()
}

// The route answers the engine's proposals with Toulouse times: their meeting time as asked, the trips' times as
// times of day (engine_test.go checks the conversion itself).
func TestTheAnswer(t *testing.T) {
	engine, asked := scriptedEngine(t)
	res := askProposals(t, engine, computationDeadline, "bar", `["walk", "transit"]`)
	if res.StatusCode != http.StatusOK {
		t.Fatalf("status %d: %s", res.StatusCode, body(t, res))
	}
	raw := body(t, res)
	var answer Answer
	if err := json.Unmarshal([]byte(raw), &answer); err != nil {
		t.Fatal(err)
	}
	q := asked.last()
	if len(q.Participants) != 3 || q.Participants[1].People != 2 || q.PlaceType != "bar" ||
		answer.MeetingTime != q.MeetingTime || len(answer.Places) != 2 || len(answer.Places[0].Trips) != 3 {
		t.Fatalf("asked %+v, answer %+v", q, answer)
	}
	meeting, _ := time.ParseInLocation(timeLayout, answer.MeetingTime, toulouse)
	if trip := answer.Places[0].Trips[0]; trip.Mode != ModeTransit || !trip.Departure.Equal(meeting.Add(-25*time.Minute)) {
		t.Errorf("transit trip %+v", trip)
	}
	// Times written with the offset of Toulouse, as the page reads them
	if !strings.Contains(raw, meeting.Add(-10*time.Minute).Format(time.RFC3339)) {
		t.Errorf("no walk leg leaving at %s: %s", meeting.Add(-10*time.Minute).Format(time.RFC3339), raw)
	}
}

func TestAddressesAreFlatInTheJSON(t *testing.T) {
	raw, err := json.Marshal(AnswerPlace{Name: "Bar", Address: Address{Street: "1 Rue X", City: "Toulouse"}})
	if err != nil {
		t.Fatal(err)
	}
	if s := string(raw); !strings.Contains(s, `"street":"1 Rue X"`) || !strings.Contains(s, `"city":"Toulouse"`) || strings.Contains(s, "Address") {
		t.Errorf("%s", s)
	}
}

func TestEngineDownIsA503(t *testing.T) {
	down := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "down", http.StatusServiceUnavailable)
	})
	res := askProposals(t, down, computationDeadline, "bar", `["walk", "transit"]`)
	if got := body(t, res); res.StatusCode != http.StatusServiceUnavailable || got != `{"error":"engine_unavailable"}` {
		t.Errorf("status %d, %s", res.StatusCode, got)
	}
}

func TestTooLongIsA504(t *testing.T) {
	slow := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-time.After(time.Second):
		case <-r.Context().Done():
		}
	})
	start := time.Now()
	res := askProposals(t, slow, 200*time.Millisecond, "bar", `["walk"]`)
	if got := body(t, res); res.StatusCode != http.StatusGatewayTimeout || got != `{"error":"timeout"}` {
		t.Errorf("status %d, %s", res.StatusCode, got)
	}
	if time.Since(start) > 2*time.Second {
		t.Errorf("answered after %v: the calls did not stop at the deadline", time.Since(start))
	}
}
