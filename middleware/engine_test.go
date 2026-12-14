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

// fakeEngine answers every call with handle; the client points at it, without retry delay.
func fakeEngine(t *testing.T, handle http.HandlerFunc) *EngineClient {
	t.Helper()
	server := httptest.NewServer(handle)
	t.Cleanup(server.Close)
	client := NewEngineClient(server.URL, maxComputations)
	client.retryDelay = 0
	return client
}

// scripted records the questions a scripted engine read.
type scripted struct {
	mu        sync.Mutex
	questions []engineQuestion
}

func (s *scripted) last() engineQuestion {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.questions[len(s.questions)-1]
}

// scriptedTrip is a participant's trip in the engine's format: the first participant, when they have transit, by
// transit (20 min, leaving 25 min before the meeting time, 5 min early, two legs), the others on foot (10 min, one
// leg arriving at the meeting time).
func scriptedTrip(i int, p engineParticipant) map[string]any {
	path := map[string]any{"points": "_p~iF~ps|U", "precision": 5}
	if i == 0 && p.Transit {
		return map[string]any{"mode": "transit", "seconds": 1500, "travel": 1200, "departure": -1500, "arrival": -300,
			"legs": []any{
				map[string]any{"mode": "WALK", "departure": -1500, "arrival": -1200, "to": "Carmes", "path": path},
				map[string]any{"mode": "SUBWAY", "from": "Carmes", "to": "Capitole", "departure": -1200,
					"arrival": -300, "line": "B", "stops": 3, "path": path},
			}}
	}
	return map[string]any{"mode": "walk", "seconds": 600, "travel": 600,
		"legs": []any{map[string]any{"mode": "WALK", "departure": -600, "arrival": 0, "path": path}}}
}

// scriptedEngine is a fake engine answering in the engine's format. /v1/proposals: a bar of the zone "Carmes" (one
// other place) and a station, best first. /v1/place: "node/1" reached by everyone, "node/far" not by the second
// participant, any other id refused (400 invalid_place).
func scriptedEngine(t *testing.T) (*EngineClient, *scripted) {
	t.Helper()
	s := &scripted{}
	client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		var q engineQuestion
		if err := json.NewDecoder(r.Body).Decode(&q); err != nil || r.Method != http.MethodPost {
			t.Errorf("%s %s: %v", r.Method, r.URL.Path, err)
		}
		s.mu.Lock()
		s.questions = append(s.questions, q)
		s.mu.Unlock()
		trips := func(reach func(int) bool) []any {
			var all []any
			for i, p := range q.Participants {
				if reach(i) {
					all = append(all, scriptedTrip(i, p))
				} else {
					all = append(all, nil)
				}
			}
			return all
		}
		everyone := func(int) bool { return true }
		data := map[string]any{"sources": map[string]string{"osm": "2026-10-28"}, "sha256": "0d97cd790f50"}
		switch r.URL.Path {
		case "/v1/proposals":
			_ = json.NewEncoder(w).Encode(map[string]any{
				"proposals": []int{0, 1},
				"zones": []any{map[string]any{"name": "Carmes", "kind": q.PlaceType, "places": []int{0},
					"others": []any{map[string]any{"id": "node/2", "name": "Le Deux", "category": "amenity=bar",
						"lat": 43.5979, "lon": 1.4452}}}},
				"places": []any{
					map[string]any{"id": "node/1", "name": "Le Bar", "category": "amenity=bar", "lat": 43.5978,
						"lon": 1.4450, "street": "1 rue des Carmes", "city": "Toulouse", "zone": 0, "score": 900.5,
						"trips": trips(everyone)},
					map[string]any{"id": "stop/A", "name": "Carmes", "category": "metro", "lat": 43.5978,
						"lon": 1.4457, "score": 1000, "trips": trips(everyone)},
				},
				"data": data,
			})
		case "/v1/place":
			reach := map[string]func(int) bool{"node/1": everyone, "node/far": func(i int) bool { return i != 1 }}[q.Place]
			if reach == nil {
				w.WriteHeader(http.StatusBadRequest)
				_, _ = io.WriteString(w, `{"error":"invalid_place"}`)
				return
			}
			place := map[string]any{"id": q.Place, "name": "Le Bar", "category": "amenity=bar", "lat": 43.5978,
				"lon": 1.4450, "street": "1 rue des Carmes", "reachable": reach(1), "trips": trips(reach)}
			if reach(1) {
				place["score"] = 900.5
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"place": place, "data": data})
		default:
			t.Errorf("unexpected call %s", r.URL.Path)
		}
	})
	return client, s
}

func engineQuestionOf() Question {
	return Question{MeetingTime: time.Date(2026, 12, 15, 19, 0, 0, 0, toulouse), PlaceType: "bar",
		Participants: []Participant{
			{Lat: 43.6045, Lon: 1.4442, Modes: []Mode{ModeWalk, ModeTransit}, People: 1},
			{Lat: 43.5557, Lon: 1.4746, Modes: []Mode{ModeBike, ModeCar}, People: 2},
		}}
}

func TestEngineProposalsAsksAndConvertsTheTimes(t *testing.T) {
	client, s := scriptedEngine(t)
	q := engineQuestionOf()
	answer, err := client.Proposals(context.Background(), q)
	if err != nil {
		t.Fatal(err)
	}
	asked := s.last()
	want := engineParticipant{Lat: 43.5557, Lon: 1.4746, Bike: true, Car: true, People: 2}
	if asked.MeetingTime != "2026-12-15T19:00" || asked.PlaceType != "bar" || asked.Participants[1] != want ||
		!asked.Participants[0].Walk || !asked.Participants[0].Transit || asked.Place != "" {
		t.Errorf("asked %+v", asked)
	}
	if answer.MeetingTime != "2026-12-15T19:00" || len(answer.Proposals) != 2 || answer.Data.SHA256 != "0d97cd790f50" ||
		answer.Zones[0].Others[0].ID != "node/2" || *answer.Places[0].Zone != 0 || answer.Places[1].Zone != nil {
		t.Fatalf("answer %+v", answer)
	}
	bar := answer.Places[0]
	if bar.Score != 900.5 || bar.Address.Street != "1 rue des Carmes" || len(bar.Trips) != 2 {
		t.Errorf("bar %+v", bar)
	}
	// Seconds from the meeting time become Toulouse times
	transit, walk := bar.Trips[0], bar.Trips[1]
	if !transit.Departure.Equal(q.MeetingTime.Add(-25*time.Minute)) || !transit.Arrival.Equal(q.MeetingTime.Add(-5*time.Minute)) ||
		transit.Legs[1].Line != "B" || !transit.Legs[1].Arrival.Equal(q.MeetingTime.Add(-5*time.Minute)) ||
		transit.Departure.Location() != toulouse {
		t.Errorf("transit %+v", transit)
	}
	if walk.Departure != nil || !walk.Legs[0].Departure.Equal(q.MeetingTime.Add(-10*time.Minute)) ||
		!walk.Legs[0].Arrival.Equal(q.MeetingTime) || walk.Legs[0].Path == nil {
		t.Errorf("walk %+v", walk)
	}
}

func TestEngineInconsistentProposalsAreAnError(t *testing.T) {
	for name, answer := range map[string]string{
		"a proposal out of the places": `{"proposals": [0], "zones": [], "places": [], "data": {}}`,
		"a zone's place out of them":   `{"proposals": [], "zones": [{"name": "Z", "kind": "bar", "places": [3], "others": []}], "places": [], "data": {}}`,
		"trips of another count":       `{"proposals": [], "zones": [], "places": [{"id": "a", "score": 1, "trips": []}], "data": {}}`,
		"a place without score":        `{"proposals": [], "zones": [], "places": [{"id": "a", "trips": [null, null]}], "data": {}}`,
	} {
		client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) { _, _ = io.WriteString(w, answer) })
		if _, err := client.Proposals(context.Background(), engineQuestionOf()); !errors.Is(err, errEngine) {
			t.Errorf("%s: %v", name, err)
		}
	}
}

func TestEnginePlace(t *testing.T) {
	client, s := scriptedEngine(t)
	answer, err := client.Place(context.Background(), engineQuestionOf(), "node/1")
	if err != nil {
		t.Fatal(err)
	}
	if s.last().Place != "node/1" || !answer.Place.Reachable || *answer.Place.Score != 900.5 || answer.Place.Trips[1] == nil ||
		answer.Place.Address.Street != "1 rue des Carmes" || answer.Data.SHA256 != "0d97cd790f50" {
		t.Errorf("answer %+v", answer)
	}
	answer, err = client.Place(context.Background(), engineQuestionOf(), "node/far")
	if err != nil || answer.Place.Reachable || answer.Place.Score != nil || answer.Place.Trips[1] != nil || answer.Place.Trips[0] == nil {
		t.Errorf("a place someone cannot reach: %+v, %v", answer, err)
	}
}

func TestARefusalOfTheEngineIsNotAskedAgain(t *testing.T) {
	var calls atomic.Int32
	client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		w.WriteHeader(http.StatusBadRequest)
		_, _ = io.WriteString(w, `{"error":"invalid_place"}`)
	})
	_, err := client.Place(context.Background(), engineQuestionOf(), "node/0")
	if refusal(err) != "invalid_place" || !errors.Is(err, errEngine) || calls.Load() != 1 {
		t.Errorf("error %v, %d calls", err, calls.Load())
	}
}
